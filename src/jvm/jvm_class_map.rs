//! Kotlin built-in class → JVM class mapping, plus the canonical JVM internal names / descriptors
//! the rest of the compiler must occasionally materialize. The front end speaks Kotlin types; every
//! `java/lang/…` name lives here (the JVM "part") rather than being spelled across the core.
//!
//! This is a faithful port of the reference Kotlin compiler's `JavaToKotlinClassMap`:
//!   <kotlin>/core/compiler.common.jvm/src/org/jetbrains/kotlin/builtins/jvm/JavaToKotlinClassMap.kt
//! (the `init {}` block: `addTopLevel(...)` for top-level mapped types and `mutabilityMappings`
//! for the collection read-only/mutable pairs). In the reference compiler the JVM side is obtained
//! via JDK reflection (`Comparable::class.java` etc.); the resulting `kotlin.X → java/...X` pairs
//! are reproduced here as data so krusty resolves them without a JDK class on the classpath.
//!
//! These are NOT stdlib typealiases (those — `Exception`, `RuntimeException`, … — live in
//! `*TypeAliasesKt` `@Metadata` and are read from the classpath by `classpath::scan_types`). They
//! are intrinsic to the compiler, so they are seeded unconditionally.

mod class_names;

use crate::fx_hash::{HashMap as FxHashMap, HashSet as FxHashSet};
use crate::types::{CollectionKind, MappedCollection, TypeName};
pub(crate) use class_names::{java_class, kotlin_class};

/// JVM realization of a semantic intrinsic companion. Kotlinc's `CompanionObjectMapping` consists
/// of every primitive owner plus `String` and `Enum`; derive the primitive portion from the shared
/// Kotlin/JVM mapping instead of maintaining another classifier-name list.
pub fn intrinsic_companion_to_jvm(internal: &str) -> Option<String> {
    intrinsic_companion_jvm_class(crate::types::existing_type_name(internal)?)
}

pub fn intrinsic_companion_jvm_class(classifier: TypeName) -> Option<String> {
    intrinsic_companion_owner(classifier).map(companion_object_internal)
}

/// The owner of an intrinsic companion (`kotlin/Int.Companion` → `kotlin/Int`).
fn intrinsic_companion_owner(companion: TypeName) -> Option<TypeName> {
    if companion.nested_segment_ref() != "Companion" {
        return None;
    }
    let owner = companion.nested_owner()?;
    let ids = builtin_ids();
    let primitive = ids
        .jvm_builtin
        .get(&owner)
        .is_some_and(|(_, jvm)| ids.wrapper_prim.contains_key(jvm));
    if !primitive && !owner.matches("kotlin/String") && !owner.matches("kotlin/Enum") {
        return None;
    }
    Some(owner)
}

fn companion_object_internal(owner: TypeName) -> String {
    format!("kotlin/jvm/internal/{}CompanionObject", owner.segment_ref())
}

/// kotlinc's `ClassMapperLite.mapClass`: the descriptor a metadata reader assigns a classifier's
/// class id. It is this module's mapping, and differs from the emitter's erasure only where
/// kotlinc's table does: no `Boolean.Companion`, numbered `Function`/`KFunction` interfaces only
/// through 22, no `KSuspendFunction` erasure, and an unmapped classifier (a value class or unsigned
/// type included) keeps its class id, nested segments joined by `$`.
pub fn class_mapper_lite_descriptor(classifier: TypeName) -> String {
    let signed_primitive = |ty: Ty| ty.scalar_value_repr() == Some(ty);
    let primitive = Ty::obj_name(classifier);
    if signed_primitive(primitive) {
        return super::names::type_descriptor(primitive);
    }
    if let Some(element) =
        crate::types::prim_array_element(classifier).filter(|e| signed_primitive(*e))
    {
        return format!("[{}", super::names::type_descriptor(element));
    }
    let function = super::function_classifiers::classifier(classifier).filter(|function| {
        function.identity() == classifier
            && !function.is_suspend()
            && function.arity() <= super::names::MAX_NUMBERED_FUNCTION_ARITY
    });
    let internal = if let Some(jvm) = type_name_to_jvm_builtin_internal(classifier).filter(|_| {
        !builtin_ids()
            .class_mapper_lite_unmapped
            .contains(&classifier)
    }) {
        jvm.to_owned()
    } else if let Some(function) = function {
        match function.is_reflective() {
            true => crate::types::KFUNCTION_INTERNAL.to_owned(),
            false => super::names::function_interface_internal_name(function.arity()),
        }
    } else if let Some(owner) =
        intrinsic_companion_owner(classifier).filter(|owner| Ty::obj_name(*owner) != Ty::Boolean)
    {
        companion_object_internal(owner)
    } else {
        super::names::binary_class_name(classifier)
    };
    format!("L{internal};")
}

/// [`class_mapper_lite_descriptor`] of `kotlin.Nothing`, which is a type rather than a classifier.
pub fn class_mapper_lite_nothing_descriptor() -> String {
    format!("L{NOTHING_JVM};")
}

/// [`class_mapper_lite_descriptor`] of a function type's class id, `kotlin.FunctionN` or
/// `kotlin.coroutines.SuspendFunctionN` for its arity.
pub fn class_mapper_lite_function_descriptor(arity: usize, suspend: bool) -> String {
    if suspend {
        format!("Lkotlin/coroutines/SuspendFunction{arity};")
    } else if arity <= super::names::MAX_NUMBERED_FUNCTION_ARITY {
        format!(
            "L{};",
            super::names::function_interface_internal_name(arity)
        )
    } else {
        format!("Lkotlin/Function{arity};")
    }
}

/// The JVM class `kotlin.Nothing` erases to.
const NOTHING_JVM: &str = "java/lang/Void";

/// Every simple name handled by [`kotlin_builtin_to_jvm`], used to seed the resolver's class map.
pub const BUILTIN_MAPPED_NAMES: &[&str] = &[
    "Any",
    "String",
    "CharSequence",
    "Throwable",
    "Cloneable",
    "Number",
    "Comparable",
    "Enum",
    "Annotation",
    "Iterable",
    "MutableIterable",
    "Iterator",
    "MutableIterator",
    "Collection",
    "MutableCollection",
    "List",
    "MutableList",
    "Set",
    "MutableSet",
    "ListIterator",
    "MutableListIterator",
    "Map",
    "MutableMap",
    "Nothing",
];

/// `JavaToKotlinClassMap`'s `kotlinToJava` direction, keyed by the FULL Kotlin INTERNAL name (as kotlinc
/// keys it by `FqName`) — NEVER a simple name, so `kotlin/collections/List` → `java/util/List` and a bare
/// `kotlin/List` (not a real type) simply isn't a key. Mutable variants map to the same JVM interface as
/// their read-only counterpart (`addMapping`). `None` if `internal` is not a mapped built-in.
pub fn kotlin_builtin_to_jvm(internal: &str) -> Option<&'static str> {
    Some(match internal {
        // Top-level `kotlin` package builtins.
        "kotlin/Any" => "java/lang/Object",
        "kotlin/String" => "java/lang/String",
        "kotlin/CharSequence" => "java/lang/CharSequence",
        "kotlin/Throwable" => "java/lang/Throwable",
        "kotlin/Cloneable" => "java/lang/Cloneable",
        "kotlin/Number" => "java/lang/Number",
        "kotlin/Comparable" => "java/lang/Comparable",
        "kotlin/Enum" => "java/lang/Enum",
        "kotlin/Annotation" => "java/lang/annotation/Annotation",
        "kotlin/Nothing" => NOTHING_JVM,
        // `kotlin.collections` — read-only AND mutable erase to the one JVM interface.
        "kotlin/collections/Iterable" | "kotlin/collections/MutableIterable" => {
            "java/lang/Iterable"
        }
        "kotlin/collections/Iterator" | "kotlin/collections/MutableIterator" => {
            "java/util/Iterator"
        }
        "kotlin/collections/Collection" | "kotlin/collections/MutableCollection" => {
            "java/util/Collection"
        }
        "kotlin/collections/List" | "kotlin/collections/MutableList" => "java/util/List",
        "kotlin/collections/Set" | "kotlin/collections/MutableSet" => "java/util/Set",
        "kotlin/collections/ListIterator" | "kotlin/collections/MutableListIterator" => {
            "java/util/ListIterator"
        }
        "kotlin/collections/Map" | "kotlin/collections/MutableMap" => "java/util/Map",
        "kotlin/collections/Map.Entry"
        | "kotlin/collections/Map$Entry"
        | "kotlin/collections/MutableMap.MutableEntry"
        | "kotlin/collections/MutableMap$MutableEntry" => "java/util/Map$Entry",
        _ => return None,
    })
}

/// The Kotlin (read-only) collection internal name for a JVM collection interface a generic signature
/// spells in Java terms (`java/util/List` → `kotlin/collections/List`). The inverse of the collection
/// half of [`kotlin_builtin_to_jvm`], mapping to the READ-ONLY form (a return type is read-only by
/// default, and every read-only extension also applies to the mutable subtype). Needed where a signature
/// carries the erased JVM name but the front end resolves members/extensions on the Kotlin type — e.g. a
/// `suspend fun`'s `Continuation<List<T>>` return, recovered so `.map { … }` resolves. `None` for a
/// non-collection JVM name.
pub fn jvm_collection_to_kotlin(internal: &str) -> Option<&'static str> {
    Some(match internal {
        "java/lang/Iterable" => "kotlin/collections/Iterable",
        "java/util/Iterator" => "kotlin/collections/Iterator",
        "java/util/ListIterator" => "kotlin/collections/ListIterator",
        "java/util/Collection" => "kotlin/collections/Collection",
        "java/util/List" => "kotlin/collections/List",
        "java/util/Set" => "kotlin/collections/Set",
        "java/util/Map" => "kotlin/collections/Map",
        // The front end spells the nested Kotlin type with a DOT (`kotlin/collections/Map.Entry`, see the
        // `kotlin_builtin_to_jvm` key above), not a `$` — so the reverse map must too, or a `Map.Entry`
        // extension (`component1`/`component2`) won't match a `java/util/Map$Entry` receiver.
        "java/util/Map$Entry" => "kotlin/collections/Map.Entry",
        _ => return None,
    })
}

/// The MUTABLE Kotlin collection interface a JVM collection type also realizes. A `java.util.*` collection
/// is a Kotlin PLATFORM (flexible) type — `(Mutable)List!` — so it is simultaneously the read-only face
/// ([`jvm_collection_to_kotlin`]) AND the mutable one. Adding the mutable face as a supertype lets a
/// `MutableCollection.plusAssign` / `MutableList.add` extension apply to a `java/util/ArrayList` receiver,
/// exactly as kotlinc resolves it. `None` for a non-collection JVM type.
pub fn jvm_collection_to_kotlin_mutable(internal: &str) -> Option<&'static str> {
    Some(match internal {
        "java/lang/Iterable" => "kotlin/collections/MutableIterable",
        "java/util/Iterator" => "kotlin/collections/MutableIterator",
        "java/util/ListIterator" => "kotlin/collections/MutableListIterator",
        "java/util/Collection" => "kotlin/collections/MutableCollection",
        "java/util/List" => "kotlin/collections/MutableList",
        "java/util/Set" => "kotlin/collections/MutableSet",
        "java/util/Map" => "kotlin/collections/MutableMap",
        // The mutable sibling of the read-only `Map.Entry` map above — a concrete entry (`AbstractMap`'s
        // `SimpleEntry`) supports `setValue`; front-end DOT form, not a `$`, like the read-only key.
        "java/util/Map$Entry" => "kotlin/collections/MutableMap.MutableEntry",
        _ => return None,
    })
}

/// Map a Kotlin built-in type's **simple name** to its FRONT-END Kotlin internal name. Differs from
/// [`kotlin_builtin_to_jvm`] only for the COLLECTION types: the front end keeps `List` vs `MutableList`
/// distinct (`kotlin/collections/List` vs `…/MutableList`) so the read-only/mutable distinction survives
/// until emit, where [`to_jvm_internal`] erases both to the single JVM interface (`java/util/List`). All
/// other built-ins (`String`, `Comparable`, …) have no such distinction and keep their JVM identity.
pub fn kotlin_builtin_to_internal(simple: &str) -> Option<&'static str> {
    Some(match simple {
        "Iterable" => "kotlin/collections/Iterable",
        "MutableIterable" => "kotlin/collections/MutableIterable",
        "Collection" => "kotlin/collections/Collection",
        "MutableCollection" => "kotlin/collections/MutableCollection",
        "List" => "kotlin/collections/List",
        "MutableList" => "kotlin/collections/MutableList",
        "Set" => "kotlin/collections/Set",
        "MutableSet" => "kotlin/collections/MutableSet",
        "Map" => "kotlin/collections/Map",
        "MutableMap" => "kotlin/collections/MutableMap",
        "Iterator" => "kotlin/collections/Iterator",
        "MutableIterator" => "kotlin/collections/MutableIterator",
        "ListIterator" => "kotlin/collections/ListIterator",
        "MutableListIterator" => "kotlin/collections/MutableListIterator",
        // Non-collection built-ins keep their JVM identity (no read-only/mutable distinction). The map is
        // FQN-keyed, so form the top-level Kotlin internal (`kotlin/<simple>`) before the lookup.
        other => return kotlin_builtin_to_jvm(&format!("kotlin/{other}")),
    })
}

/// Map a JVM-mapped built-in type back to the Kotlin built-in whose `.kotlin_builtins` metadata declares
/// the Kotlin-only members it carries (`java/lang/CharSequence` → `kotlin/CharSequence` for `get`/`length`,
/// `java/lang/Number` → `kotlin/Number` for `toInt`/…, `java/lang/Comparable` → `kotlin/Comparable` for
/// `compareTo`). These are the mapped types whose Kotlin API differs from the JVM class's own methods;
/// `String`/`Any`/`Throwable` members resolve on the JVM class directly, and the collection types keep
/// their `kotlin/collections/…` identity in the front end. `None` for anything else.
pub fn jvm_to_kotlin_builtin_with_members(internal: &str) -> Option<&'static str> {
    Some(match internal {
        "java/lang/CharSequence" => "kotlin/CharSequence",
        "java/lang/Number" => "kotlin/Number",
        "java/lang/Comparable" => "kotlin/Comparable",
        _ => return None,
    })
}

pub fn jvm_to_kotlin_builtin_with_members_name(internal: TypeName) -> Option<TypeName> {
    builtin_ids().with_members.get(&internal).copied()
}

/// The canonical Kotlin builtin declaration whose source metadata describes a mapped JVM type. Every
/// erasure group mapping both ways contributes one owner here; for read-only/mutable collection
/// siblings the read-only declaration is canonical. Consumers asking for `.kotlin_builtins` facts therefore never rebuild
/// partial collection-vs-class mapping branches or maintain a separate per-name capability table.
pub fn jvm_to_kotlin_builtin_metadata_name(internal: TypeName) -> Option<TypeName> {
    builtin_ids().metadata_owner.get(&internal).copied()
}

/// Every Kotlin declaration represented by one mapped JVM owner. Collection read-only/mutable
/// siblings intentionally share a JVM interface, so a physical member target must be matched
/// against this complete declaration family before its semantic owner is known.
pub(crate) fn jvm_to_kotlin_builtin_metadata_declarations(
    internal: TypeName,
) -> &'static [TypeName] {
    let ids = builtin_ids();
    let Some(group) = ids.erasure_group.get(&internal).copied() else {
        return &[];
    };
    &ids.metadata_declarations[usize::from(group)]
}

/// Whether a resolved JVM internal name denotes a `Throwable` subtype, recognised structurally by
/// the JDK naming convention (`…Exception`/`…Error`, or `java/lang/Throwable` itself). Used only to
/// admit the no-arg / single-`String` constructor shapes every JDK throwable provides — the type
/// itself is resolved from the classpath, not from a hardcoded enumeration.
pub fn is_throwable_internal(internal: &str) -> bool {
    internal == "java/lang/Throwable"
        || internal.ends_with("Exception")
        || internal.ends_with("Error")
}

use crate::types::{Ty, TyKind};

/// The JVM wrapper (box) class internal name for a Kotlin primitive's INTERNAL NAME
/// (`kotlin/Int` → `java/lang/Integer`), or `None` if `internal` is not a Kotlin primitive name.
/// The single source of truth for the boxed form, shared by the emit-only boxing in
/// [`to_jvm_internal`], the `Ty`-keyed [`wrapper_internal`], and descriptor callers in the backend
/// and plugins — so the primitive→wrapper table is listed exactly once.
/// Unsigned types box to their own inline class.
pub fn kotlin_prim_to_wrapper(internal: &str) -> Option<&'static str> {
    Some(match internal {
        "kotlin/Int" => "java/lang/Integer",
        "kotlin/Long" => "java/lang/Long",
        "kotlin/Short" => "java/lang/Short",
        "kotlin/Byte" => "java/lang/Byte",
        "kotlin/Double" => "java/lang/Double",
        "kotlin/Float" => "java/lang/Float",
        "kotlin/Boolean" => "java/lang/Boolean",
        "kotlin/Char" => "java/lang/Character",
        "kotlin/UByte" => "kotlin/UByte",
        "kotlin/UShort" => "kotlin/UShort",
        "kotlin/UInt" => "kotlin/UInt",
        "kotlin/ULong" => "kotlin/ULong",
        _ => return None,
    })
}

/// Inverse of [`kotlin_prim_to_wrapper`]: the Kotlin primitive internal name for a JVM box class
/// (`java/lang/Long` → `kotlin/Long`), or `None` if `internal` is not a boxed primitive. A generic type
/// argument (e.g. `Continuation<T>` in a `suspend fun`'s signature) always carries the BOXED form, so
/// recovering the source primitive return needs this inverse. Unsigned inline-class wrappers are
/// intentionally omitted — they are not `java/lang/*` boxes and keep their own identity.
pub fn wrapper_to_kotlin_prim(internal: &str) -> Option<&'static str> {
    Some(match internal {
        "java/lang/Integer" => "kotlin/Int",
        "java/lang/Long" => "kotlin/Long",
        "java/lang/Short" => "kotlin/Short",
        "java/lang/Byte" => "kotlin/Byte",
        "java/lang/Double" => "kotlin/Double",
        "java/lang/Float" => "kotlin/Float",
        "java/lang/Boolean" => "kotlin/Boolean",
        "java/lang/Character" => "kotlin/Char",
        _ => return None,
    })
}

pub fn wrapper_to_kotlin_prim_name(internal: TypeName) -> Option<&'static str> {
    builtin_ids().wrapper_prim.get(&internal).copied()
}

/// Map a Kotlin built-in type's internal name to its JVM name (`kotlin/Any` → `java/lang/Object`).
/// Any other name — a user class, a JDK class already named in JVM form, a Kotlin stdlib class with
/// no JVM-builtin counterpart — passes through unchanged. Applied at the Ty→bytecode boundary.
pub fn to_jvm_internal(internal: &str) -> &str {
    // Emit-only: a BOXED primitive used as a reference (the element of `Array<Int>` = `[Ljava/lang/
    // Integer;`). The front end carries it as the Kotlin primitive name (`kotlin/Int`); only here does
    // it erase to the JVM wrapper. ONE-WAY (boxed primitives are never read back from the classpath
    // under these names), so it stays out of the classifier erasure groups.
    if let Some(wrapper) = kotlin_prim_to_wrapper(internal) {
        return wrapper;
    }
    // `JavaToKotlinClassMap` (`kotlinToJava`), keyed by full Kotlin internal name — the codegen erasure
    // kotlinc's `KotlinTypeMapper` performs: `kotlin/Number` → `java/lang/Number`,
    // `kotlin/collections/MutableList` → `java/util/List`, `kotlin/Throwable` → `java/lang/Throwable`, …
    // The FRONT END keeps the Kotlin identity (own hierarchy/members, read-only vs mutable); only here, at
    // the JVM boundary, does it erase. The inverse chooses each erasure group's canonical Kotlin
    // declaration; for collection groups that is the read-only declaration.
    // Covers the top-level Kotlin mapped built-ins too (`kotlin/CharSequence` → `java/lang/CharSequence`,
    // `kotlin/Number`, `kotlin/Enum`, …), since they are keyed by their full internal name here.
    if let Some(j) = kotlin_builtin_to_jvm(internal) {
        return j;
    }
    if names_reflective_function(internal) {
        return crate::types::KFUNCTION_INTERNAL;
    }
    // `kotlin/Function{N}` is a METADATA-only name (what `@Metadata` calls a function type); the
    // runtime class is `kotlin/jvm/functions/Function{N}`. A consumer that materializes a
    // metadata-decoded function type into bytecode (a checkcast on an alias-expanded return) must
    // erase it here or reference a class that does not exist (corpus
    // `nestedFunctionTypeAliasExpansion.kt`: NoClassDefFoundError kotlin/Function1).
    if let Some(arity) = internal
        .strip_prefix("kotlin/Function")
        .and_then(|n| n.parse::<usize>().ok())
    {
        return super::names::FUNCTION_N_INTERNAL
            .get(arity)
            .copied()
            .unwrap_or("kotlin/jvm/functions/FunctionN");
    }
    internal
}

/// Whether `internal` names a reflective function classifier (`kotlin/reflect/KFunction1`). Every
/// class constant lookup asks, and finding a spelling's identity probes the name tree once per
/// package segment, so the answer for an interned name, which stays interned, is remembered.
fn names_reflective_function(internal: &str) -> bool {
    thread_local! {
        static BY_SPELLING: std::cell::RefCell<FxHashMap<Box<str>, bool>> =
            std::cell::RefCell::default();
    }
    if let Some(reflective) = BY_SPELLING.with(|known| known.borrow().get(internal).copied()) {
        return reflective;
    }
    let Some(identity) = crate::types::existing_type_name(internal) else {
        return false;
    };
    let reflective = super::function_classifiers::is_reflective_function_classifier(identity);
    BY_SPELLING.with(|known| known.borrow_mut().insert(internal.into(), reflective));
    reflective
}

/// Which declaration supplies a mapped builtin's SOURCE member/supertype scope. This is part of the
/// Kotlin↔JVM mapping itself, not a classpath-loading heuristic: `KotlinDeclaration` means the JVM class
/// is only the physical realization and its Java API must not be joined into the Kotlin source scope.
/// The other mapped builtins remain joined until krusty implements kotlinc's JVM-visible-method whitelist.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BuiltinScopeProvenance {
    JoinedWithJvm,
    KotlinDeclaration,
    /// The Kotlin spelling's scope is its Kotlin declaration, while the JVM class named explicitly
    /// stays an ordinary Java class with every member it declares (`kotlin.Any` has no `getClass`,
    /// `(x as java.lang.Object).getClass()` does).
    KotlinDeclarationOnKotlinSpelling,
    /// The Kotlin spelling's scope joins the JVM class's members (minus the hidden ones), while the
    /// JVM class named explicitly stays an ordinary Java class with every member it declares
    /// (`kotlin.Enum` has no `declaringClass`, `(x as java.lang.Enum<*>).declaringClass` does).
    JoinedWithJvmOnKotlinSpelling,
}

/// One Kotlin-to-JVM erasure identity group.
///
/// Most JVM classifiers in this table are also imported as the corresponding Kotlin builtin
/// (`java.util.List` has Kotlin's mapped `List!` view). `kotlin.Nothing` is intentionally different:
/// it erases to `java.lang.Void`, but a Java declaration that explicitly writes `java.lang.Void` still
/// denotes that ordinary Java class, not Kotlin's bottom type. Keeping that direction on the group
/// prevents the classpath reader from inferring semantic identity from a shared descriptor.
struct ErasureGroup {
    kotlin_names: &'static [&'static str],
    jvm_name: &'static str,
    scope: BuiltinScopeProvenance,
    maps_java_source_to_kotlin: bool,
    /// The mapped JVM realization implements `java.io.Serializable`. This is a platform-mapping
    /// fact used by the JVM builtins customizer even when the compile classpath omits the JDK.
    java_serializable: bool,
    /// For a collection group, which Kotlin collection it maps and the index into `kotlin_names`
    /// where the mutable face's spellings begin (the read-only face's spellings come first).
    collection: Option<(CollectionKind, usize)>,
    /// kotlinc's `ClassMapperLite` has no entry for this group's Kotlin names (`JavaToKotlinClassMap`
    /// maps them, a metadata reader's descriptor reconstruction does not), so a reader rebuilds
    /// their class id verbatim.
    unmapped_by_class_mapper_lite: bool,
}

impl ErasureGroup {
    const fn mapped(
        kotlin_names: &'static [&'static str],
        jvm_name: &'static str,
        scope: BuiltinScopeProvenance,
    ) -> Self {
        Self {
            kotlin_names,
            jvm_name,
            scope,
            maps_java_source_to_kotlin: true,
            java_serializable: false,
            collection: None,
            unmapped_by_class_mapper_lite: false,
        }
    }

    const fn collection(
        kotlin_names: &'static [&'static str],
        mutable_from: usize,
        jvm_name: &'static str,
        kind: CollectionKind,
    ) -> Self {
        Self {
            kotlin_names,
            jvm_name,
            scope: BuiltinScopeProvenance::KotlinDeclaration,
            maps_java_source_to_kotlin: true,
            java_serializable: false,
            collection: Some((kind, mutable_from)),
            unmapped_by_class_mapper_lite: false,
        }
    }

    const fn erasure_only(
        kotlin_names: &'static [&'static str],
        jvm_name: &'static str,
        scope: BuiltinScopeProvenance,
    ) -> Self {
        Self {
            kotlin_names,
            jvm_name,
            scope,
            maps_java_source_to_kotlin: false,
            java_serializable: false,
            collection: None,
            unmapped_by_class_mapper_lite: false,
        }
    }

    const fn java_serializable(mut self) -> Self {
        self.java_serializable = true;
        self
    }

    const fn unmapped_by_class_mapper_lite(mut self) -> Self {
        self.unmapped_by_class_mapper_lite = true;
        self
    }
}

/// The JVM-erasure identity groups: each group's Kotlin internal names, the single JVM internal name
/// they erase to, and the semantic source-scope policy. Keeping all three facts in the same table prevents
/// the classpath loader from reconstructing a parallel collection/String name list that can drift.
const ERASURE_GROUPS: &[ErasureGroup] = &[
    ErasureGroup::mapped(
        &["kotlin/Any"],
        "java/lang/Object",
        BuiltinScopeProvenance::KotlinDeclarationOnKotlinSpelling,
    ),
    ErasureGroup::mapped(
        &["kotlin/String"],
        "java/lang/String",
        BuiltinScopeProvenance::KotlinDeclarationOnKotlinSpelling,
    )
    .java_serializable(),
    ErasureGroup::mapped(
        &["kotlin/CharSequence"],
        "java/lang/CharSequence",
        BuiltinScopeProvenance::JoinedWithJvmOnKotlinSpelling,
    ),
    ErasureGroup::mapped(
        &["kotlin/Throwable"],
        "java/lang/Throwable",
        BuiltinScopeProvenance::JoinedWithJvmOnKotlinSpelling,
    )
    .java_serializable(),
    ErasureGroup::mapped(
        &["kotlin/Cloneable"],
        "java/lang/Cloneable",
        BuiltinScopeProvenance::JoinedWithJvmOnKotlinSpelling,
    ),
    ErasureGroup::mapped(
        &["kotlin/Number"],
        "java/lang/Number",
        BuiltinScopeProvenance::JoinedWithJvmOnKotlinSpelling,
    )
    .java_serializable(),
    ErasureGroup::mapped(
        &["kotlin/Comparable"],
        "java/lang/Comparable",
        BuiltinScopeProvenance::JoinedWithJvmOnKotlinSpelling,
    ),
    ErasureGroup::mapped(
        &["kotlin/Enum"],
        "java/lang/Enum",
        BuiltinScopeProvenance::JoinedWithJvmOnKotlinSpelling,
    )
    .java_serializable(),
    ErasureGroup::mapped(
        &["kotlin/Annotation"],
        "java/lang/annotation/Annotation",
        BuiltinScopeProvenance::JoinedWithJvmOnKotlinSpelling,
    ),
    ErasureGroup::erasure_only(
        &["kotlin/Nothing"],
        NOTHING_JVM,
        BuiltinScopeProvenance::JoinedWithJvm,
    ),
    ErasureGroup::collection(
        &[
            "kotlin/collections/Iterable",
            "kotlin/collections/MutableIterable",
        ],
        1,
        "java/lang/Iterable",
        CollectionKind::Iterable,
    ),
    ErasureGroup::collection(
        &[
            "kotlin/collections/Iterator",
            "kotlin/collections/MutableIterator",
        ],
        1,
        "java/util/Iterator",
        CollectionKind::Iterator,
    ),
    ErasureGroup::collection(
        &[
            "kotlin/collections/ListIterator",
            "kotlin/collections/MutableListIterator",
        ],
        1,
        "java/util/ListIterator",
        CollectionKind::ListIterator,
    ),
    ErasureGroup::collection(
        &[
            "kotlin/collections/Collection",
            "kotlin/collections/MutableCollection",
        ],
        1,
        "java/util/Collection",
        CollectionKind::Collection,
    ),
    ErasureGroup::collection(
        &["kotlin/collections/List", "kotlin/collections/MutableList"],
        1,
        "java/util/List",
        CollectionKind::List,
    ),
    ErasureGroup::collection(
        &["kotlin/collections/Set", "kotlin/collections/MutableSet"],
        1,
        "java/util/Set",
        CollectionKind::Set,
    ),
    ErasureGroup::collection(
        &["kotlin/collections/Map", "kotlin/collections/MutableMap"],
        1,
        "java/util/Map",
        CollectionKind::Map,
    ),
    ErasureGroup::collection(
        &[
            "kotlin/collections/Map.Entry",
            "kotlin/collections/Map$Entry",
            "kotlin/collections/MutableMap.MutableEntry",
            "kotlin/collections/MutableMap$MutableEntry",
        ],
        2,
        "java/util/Map$Entry",
        CollectionKind::MapEntry,
    ),
    // `JavaToKotlinClassMap`'s atomics map Kotlin to Java only: the Kotlin declaration keeps its
    // own scope, and a Java `AtomicInteger` stays that Java class.
    ErasureGroup::erasure_only(
        &["kotlin/concurrent/atomics/AtomicInt"],
        "java/util/concurrent/atomic/AtomicInteger",
        BuiltinScopeProvenance::KotlinDeclaration,
    )
    .unmapped_by_class_mapper_lite(),
    ErasureGroup::erasure_only(
        &["kotlin/concurrent/atomics/AtomicLong"],
        "java/util/concurrent/atomic/AtomicLong",
        BuiltinScopeProvenance::KotlinDeclaration,
    )
    .unmapped_by_class_mapper_lite(),
    ErasureGroup::erasure_only(
        &["kotlin/concurrent/atomics/AtomicBoolean"],
        "java/util/concurrent/atomic/AtomicBoolean",
        BuiltinScopeProvenance::KotlinDeclaration,
    )
    .unmapped_by_class_mapper_lite(),
    ErasureGroup::erasure_only(
        &["kotlin/concurrent/atomics/AtomicReference"],
        "java/util/concurrent/atomic/AtomicReference",
        BuiltinScopeProvenance::KotlinDeclaration,
    )
    .unmapped_by_class_mapper_lite(),
    ErasureGroup::erasure_only(
        &["kotlin/concurrent/atomics/AtomicIntArray"],
        "java/util/concurrent/atomic/AtomicIntegerArray",
        BuiltinScopeProvenance::KotlinDeclaration,
    )
    .unmapped_by_class_mapper_lite(),
    ErasureGroup::erasure_only(
        &["kotlin/concurrent/atomics/AtomicLongArray"],
        "java/util/concurrent/atomic/AtomicLongArray",
        BuiltinScopeProvenance::KotlinDeclaration,
    )
    .unmapped_by_class_mapper_lite(),
    ErasureGroup::erasure_only(
        &["kotlin/concurrent/atomics/AtomicArray"],
        "java/util/concurrent/atomic/AtomicReferenceArray",
        BuiltinScopeProvenance::KotlinDeclaration,
    )
    .unmapped_by_class_mapper_lite(),
];

/// Id-keyed views of the curated builtin tables, interned once. Hot resolution paths compare
/// `TypeName` ids through these maps instead of locking the global name tree per string compare.
struct BuiltinIds {
    erasure_group: FxHashMap<TypeName, u8>,
    /// Kotlin declarations in each erasure group, indexed by `erasure_group`.
    metadata_declarations: Vec<Box<[TypeName]>>,
    /// Any builtin (Kotlin or JVM spelling, primitives included) → its canonical JVM internal.
    jvm_builtin: FxHashMap<TypeName, (&'static str, TypeName)>,
    /// JVM classifier that a Java source declaration denotes → its canonical Kotlin classifier.
    /// Groups that erase without that inverse (`kotlin/Nothing` → `java/lang/Void`) are absent.
    source_to_kotlin: FxHashMap<TypeName, TypeName>,
    /// JVM classifier of a one-way group → its Kotlin classifier. A Java declaration naming it does
    /// not denote the Kotlin declaration, but overrides one through it.
    one_way_to_kotlin: FxHashMap<TypeName, TypeName>,
    /// JVM classifiers whose explicit spelling in a Kotlin type reference names the Java class
    /// itself rather than the group's Kotlin declaration (provenance
    /// [`BuiltinScopeProvenance::KotlinDeclarationOnKotlinSpelling`]).
    explicit_jvm_spellings: FxHashSet<TypeName>,
    /// Groups whose JVM face is a `java/util/*` collection interface, as a bitmask by group index.
    collection_groups: u32,
    /// Groups whose Kotlin metadata declaration replaces, rather than joins, the JVM source scope.
    authoritative_scope_groups: u32,
    /// Kotlin spellings whose declaration is authoritative although the group's JVM class is not.
    authoritative_kotlin_spellings: FxHashSet<TypeName>,
    /// Erasure groups whose JVM realization implements `java.io.Serializable`.
    java_serializable_groups: u32,
    one_way_groups: u32,
    /// Kotlin names of groups `ClassMapperLite` leaves unmapped.
    class_mapper_lite_unmapped: FxHashSet<TypeName>,
    coll_to_kotlin: FxHashMap<TypeName, TypeName>,
    coll_to_kotlin_mutable: FxHashMap<TypeName, TypeName>,
    wrapper_prim: FxHashMap<TypeName, &'static str>,
    /// Kotlin primitive classifier → its boxed spelling and the interned classifier. Unsigned
    /// types box to themselves. Built once from [`kotlin_prim_to_wrapper`].
    prim_wrapper: FxHashMap<TypeName, (&'static str, TypeName)>,
    with_members: FxHashMap<TypeName, TypeName>,
    /// Canonical Kotlin declaration whose `.kotlin_builtins` record describes a JVM-mapped owner.
    /// Read-only collection faces win for erasure groups with mutable siblings, matching the frontend
    /// identity already used for a raw JVM collection return.
    metadata_owner: FxHashMap<TypeName, TypeName>,
    /// Each Kotlin collection spelling → the collection it names and which face it is.
    mapped_collection: FxHashMap<TypeName, MappedCollection>,
}

fn builtin_ids() -> &'static BuiltinIds {
    static IDS: std::sync::OnceLock<BuiltinIds> = std::sync::OnceLock::new();
    IDS.get_or_init(|| {
        let tn = crate::types::type_name;
        let mut erasure_group = FxHashMap::default();
        let mut metadata_declarations = Vec::with_capacity(ERASURE_GROUPS.len());
        let mut jvm_builtin = FxHashMap::default();
        let mut source_to_kotlin = FxHashMap::default();
        let mut one_way_to_kotlin = FxHashMap::default();
        let mut collection_groups = 0u32;
        let mut authoritative_scope_groups = 0u32;
        let mut authoritative_kotlin_spellings = FxHashSet::default();
        let mut explicit_jvm_spellings = FxHashSet::default();
        let mut java_serializable_groups = 0u32;
        let mut one_way_groups = 0u32;
        let mut class_mapper_lite_unmapped = FxHashSet::default();
        let mut coll_to_kotlin = FxHashMap::default();
        let mut coll_to_kotlin_mutable = FxHashMap::default();
        let mut with_members = FxHashMap::default();
        let mut metadata_owner = FxHashMap::default();
        let mut mapped_collection = FxHashMap::default();
        for (group, mapping) in ERASURE_GROUPS.iter().enumerate() {
            let ErasureGroup {
                kotlin_names,
                jvm_name,
                scope,
                maps_java_source_to_kotlin,
                java_serializable,
                collection,
                unmapped_by_class_mapper_lite,
            } = mapping;
            if let Some((kind, mutable_from)) = collection {
                for (index, kotlin_name) in kotlin_names.iter().enumerate() {
                    let face = MappedCollection {
                        kind: *kind,
                        mutable: index >= *mutable_from,
                    };
                    mapped_collection.insert(tn(kotlin_name), face);
                }
            }
            let g = u8::try_from(group).expect("erasure group count fits u8");
            let jvm_id = tn(jvm_name);
            let mut declarations = kotlin_names
                .first()
                .map(|name| vec![tn(name)])
                .unwrap_or_default();
            if let Some(mutable) = jvm_collection_to_kotlin_mutable(jvm_name) {
                let mutable = tn(mutable);
                if !declarations.contains(&mutable) {
                    declarations.push(mutable);
                }
            }
            metadata_declarations.push(declarations.into_boxed_slice());
            // Every erasure group is declared by a Kotlin builtin. Keeping the inverse beside the
            // forward identity table prevents consumers from reconstructing only the collection or
            // Kotlin-only-member subsets and silently missing mapped types such as Cloneable/String.
            // A one-way group's JVM class is not its Kotlin declaration: a Java `AtomicInteger`
            // keeps its own scope, names and signature, and is not a Kotlin `AtomicInt`.
            if let Some(kotlin_name) = kotlin_names.first().filter(|_| *maps_java_source_to_kotlin)
            {
                let kotlin_id = tn(kotlin_name);
                metadata_owner.insert(jvm_id, kotlin_id);
                source_to_kotlin.insert(jvm_id, kotlin_id);
            }
            for kotlin_name in *kotlin_names {
                let id = tn(kotlin_name);
                if *unmapped_by_class_mapper_lite {
                    class_mapper_lite_unmapped.insert(id);
                }
                erasure_group.insert(id, g);
                jvm_builtin.insert(id, (*jvm_name, jvm_id));
            }
            erasure_group.insert(jvm_id, g);
            jvm_builtin.insert(jvm_id, (*jvm_name, jvm_id));
            if jvm_name.starts_with("java/util/") {
                collection_groups |= 1 << group;
            }
            if *scope == BuiltinScopeProvenance::KotlinDeclaration {
                authoritative_scope_groups |= 1 << group;
            }
            if *scope == BuiltinScopeProvenance::KotlinDeclarationOnKotlinSpelling {
                authoritative_kotlin_spellings.extend(kotlin_names.iter().map(|name| tn(name)));
            }
            if matches!(
                scope,
                BuiltinScopeProvenance::KotlinDeclarationOnKotlinSpelling
                    | BuiltinScopeProvenance::JoinedWithJvmOnKotlinSpelling
            ) {
                explicit_jvm_spellings.insert(jvm_id);
            }
            if *java_serializable {
                java_serializable_groups |= 1 << group;
            }
            if !*maps_java_source_to_kotlin {
                one_way_groups |= 1 << group;
                if let Some(kotlin_name) = kotlin_names.first() {
                    one_way_to_kotlin.insert(jvm_id, tn(kotlin_name));
                }
            }
            if let Some(kotlin) = jvm_collection_to_kotlin(jvm_name) {
                coll_to_kotlin.insert(jvm_id, tn(kotlin));
            }
            if let Some(kotlin) = jvm_collection_to_kotlin_mutable(jvm_name) {
                coll_to_kotlin_mutable.insert(jvm_id, tn(kotlin));
            }
            if let Some(kotlin) = jvm_to_kotlin_builtin_with_members(jvm_name) {
                with_members.insert(jvm_id, tn(kotlin));
            }
        }
        let mut prim_wrapper = FxHashMap::default();
        for internal in [
            "kotlin/Int",
            "kotlin/Long",
            "kotlin/Short",
            "kotlin/Byte",
            "kotlin/Double",
            "kotlin/Float",
            "kotlin/Boolean",
            "kotlin/Char",
            "kotlin/UByte",
            "kotlin/UShort",
            "kotlin/UInt",
            "kotlin/ULong",
        ] {
            let wrapper = kotlin_prim_to_wrapper(internal).expect("primitive wrapper table");
            prim_wrapper.insert(tn(internal), (wrapper, tn(wrapper)));
        }
        let mut wrapper_prim = FxHashMap::default();
        for wrapper in [
            "java/lang/Integer",
            "java/lang/Long",
            "java/lang/Short",
            "java/lang/Byte",
            "java/lang/Double",
            "java/lang/Float",
            "java/lang/Boolean",
            "java/lang/Character",
        ] {
            let prim = wrapper_to_kotlin_prim(wrapper).expect("wrapper table covers JVM boxes");
            let wrapper_id = tn(wrapper);
            wrapper_prim.insert(wrapper_id, prim);
            jvm_builtin.insert(wrapper_id, (wrapper, wrapper_id));
            jvm_builtin.insert(tn(prim), (wrapper, wrapper_id));
        }
        BuiltinIds {
            erasure_group,
            metadata_declarations,
            jvm_builtin,
            source_to_kotlin,
            one_way_to_kotlin,
            collection_groups,
            authoritative_scope_groups,
            authoritative_kotlin_spellings,
            explicit_jvm_spellings,
            java_serializable_groups,
            one_way_groups,
            class_mapper_lite_unmapped,
            coll_to_kotlin,
            coll_to_kotlin_mutable,
            wrapper_prim,
            prim_wrapper,
            with_members,
            metadata_owner,
            mapped_collection,
        }
    })
}

/// The Kotlin collection a classifier names and which face of it, when it is one of the collection
/// builtins mapped onto a JVM collection interface. Keyed by the Kotlin declaration's identity, so
/// the platform interface itself (`java/util/List`) is not a collection face.
pub fn mapped_collection(internal: TypeName) -> Option<MappedCollection> {
    builtin_ids().mapped_collection.get(&internal).copied()
}

/// Compare a semantic Kotlin/internal class name with a JVM-erased internal name without rendering the
/// semantic name first.
pub fn type_name_maps_to_jvm_internal(internal: TypeName, jvm_internal: &str) -> bool {
    match ERASURE_GROUPS
        .iter()
        .position(|mapping| mapping.jvm_name == jvm_internal)
    {
        Some(group) => {
            jvm_erasure_group(internal) == Some(u8::try_from(group).expect("group fits u8"))
        }
        None => internal.matches(jvm_internal),
    }
}

/// Whether a mapped builtin's decoded Kotlin declaration is authoritative for its source-level
/// members and supertypes. This answers only the mapping-policy question; callers must separately
/// verify that the declaration was actually decoded before replacing classfile data.
pub fn mapped_builtin_has_authoritative_kotlin_scope(internal: TypeName) -> bool {
    let ids = builtin_ids();
    ids.authoritative_kotlin_spellings.contains(&internal)
        || jvm_erasure_group(internal)
            .is_some_and(|group| ids.authoritative_scope_groups & (1 << group) != 0)
}

/// Whether a mapped builtin's JVM class is only its realization, never a face of it: a Kotlin
/// `AtomicInt` constructs as its declaration states, without `AtomicInteger`'s other constructors.
pub(super) fn mapped_builtin_is_one_way(internal: TypeName) -> bool {
    let ids = builtin_ids();
    jvm_erasure_group(internal).is_some_and(|group| ids.one_way_groups & (1 << group) != 0)
}

/// The Kotlin classifier a Java declaration's input of the one-way mapped JVM class `internal`
/// overrides through: kotlinc's Java override checker matches a Kotlin `AtomicInt` input with a
/// Java `AtomicInteger` one, although the Java type never denotes the Kotlin declaration.
pub(super) fn one_way_java_override_classifier(internal: TypeName) -> Option<TypeName> {
    builtin_ids().one_way_to_kotlin.get(&internal).copied()
}

/// Whether the JVM realization in the authoritative Kotlin/JVM builtin map implements
/// `java.io.Serializable`. Signed primitives inherit the fact from their mapped wrapper; unsigned
/// inline classes are not JVM-mapped builtins and therefore do not.
pub(super) fn mapped_builtin_is_java_serializable(internal: TypeName) -> bool {
    let ids = builtin_ids();
    jvm_erasure_group(internal)
        .is_some_and(|group| ids.java_serializable_groups & (1 << group) != 0)
        || is_boxed_primitive_classifier(internal)
}

fn jvm_erasure_group(internal: TypeName) -> Option<u8> {
    builtin_ids().erasure_group.get(&internal).copied()
}

/// Compare two id-backed class names by their JVM erasure identity without materializing either name.
pub fn type_names_map_to_same_jvm_internal(left: TypeName, right: TypeName) -> bool {
    left == right
        || jvm_erasure_group(left)
            .zip(jvm_erasure_group(right))
            .is_some_and(|(left, right)| left == right)
}

pub fn type_name_maps_to_jvm_collection_interface(internal: TypeName) -> bool {
    let ids = builtin_ids();
    jvm_erasure_group(internal).is_some_and(|g| ids.collection_groups & (1 << g) != 0)
        || internal.starts_with("java/util/")
}

/// Whether `internal` is a KOTLIN semantic face of a collection erasure group, as opposed to the
/// group's JVM `java/util/*` face. Derive this from the shared builtin mapping table rather than a
/// package-prefix test: adding or renaming a mapped collection then updates every consumer through the
/// one erasure policy, and metadata cannot replace a semantic Kotlin name with an emit-only JVM name.
pub fn is_kotlin_collection_type_name(internal: TypeName) -> bool {
    type_name_maps_to_jvm_collection_interface(internal)
        && builtin_ids()
            .jvm_builtin
            .get(&internal)
            .is_some_and(|(_, jvm_name)| *jvm_name != internal)
}

pub fn jvm_collection_to_kotlin_type_name(internal: TypeName) -> Option<TypeName> {
    builtin_ids().coll_to_kotlin.get(&internal).copied()
}

pub fn jvm_collection_to_kotlin_mutable_type_name(internal: TypeName) -> Option<TypeName> {
    builtin_ids().coll_to_kotlin_mutable.get(&internal).copied()
}

/// Whether this exact resolved identity is one of the JVM/Kotlin faces in a mapped collection
/// erasure group. A class merely declared under either package is not a collection face; the shared
/// erasure table is the semantic source of truth.
pub fn is_mapped_collection_face(internal: TypeName) -> bool {
    let jvm = to_jvm_type_name(internal);
    jvm_collection_to_kotlin_type_name(jvm).is_some()
        && jvm_collection_to_kotlin_mutable_type_name(jvm).is_some()
}

/// The read-only upper face of a Java collection platform type. The classpath provider exposes
/// this resolved relation to common inference; consumers never compare collection spellings or
/// depend on JVM erasure groups directly.
pub fn platform_flexible_upper_bound(lower: Ty) -> Ty {
    let TyKind::Obj(lower_owner, arguments) = lower.kind() else {
        return lower;
    };
    let jvm = to_jvm_type_name(lower_owner);
    if jvm_collection_to_kotlin_mutable_type_name(jvm) != Some(lower_owner) {
        return lower;
    }
    let Some(upper) = jvm_collection_to_kotlin_type_name(jvm) else {
        return lower;
    };
    Ty::obj_args_name(upper, arguments.as_slice())
}

pub fn type_name_to_jvm_builtin_internal(internal: TypeName) -> Option<&'static str> {
    builtin_ids().jvm_builtin.get(&internal).map(|(s, _)| *s)
}

pub fn to_jvm_type_name(internal: TypeName) -> TypeName {
    builtin_ids()
        .jvm_builtin
        .get(&internal)
        .map_or(internal, |(_, id)| *id)
}

/// Whether a semantic classifier is represented by the JVM root reference classifier.
pub fn is_jvm_erased_top(internal: TypeName) -> bool {
    to_jvm_type_name(internal) == crate::types::wk::java_object()
}

/// Declaration owner for a member of a classifier realized by `java/lang/Object`.
///
/// `kotlin/Any` is loaded from `java/lang/Object.class`. A member without its own owner
/// therefore keeps that classfile identity, while the semantic classifier stays `kotlin/Any`.
/// Recorded owners and every other mapped builtin are unchanged.
pub(super) fn erased_top_member_owner(
    classifier: TypeName,
    recorded: Option<TypeName>,
) -> TypeName {
    if let Some(owner) = recorded {
        return owner;
    }
    if is_jvm_erased_top(classifier) {
        to_jvm_type_name(classifier)
    } else {
        classifier
    }
}

/// Physical classifier identity written to a JVM classfile for a semantic classifier. Unlike
/// [`to_jvm_type_name`], this also covers function-classifier families and intrinsic companions,
/// whose physical names are computed from semantic facts rather than the fixed erasure table.
pub fn to_jvm_classfile_type_name(internal: TypeName) -> TypeName {
    let physical = if let Some(intrinsic) = intrinsic_companion_jvm_class(internal) {
        crate::types::type_name(&intrinsic)
    } else if let Some(function) = super::function_classifiers::classifier(internal) {
        if function.is_reflective() {
            crate::types::type_name(crate::types::KFUNCTION_INTERNAL)
        } else {
            // `SuspendFunctionN` is not a class. Its JVM erasure is `Function{N+1}`, the same
            // carrier as the suspend function type (the extra slot is the continuation).
            let runtime = super::names::function_interface_internal_name(
                function.arity() + usize::from(function.is_suspend()),
            );
            crate::types::type_name(&runtime)
        }
    } else {
        to_jvm_type_name(internal)
    };
    classfile_nested_identity(physical)
}

/// Classfile identity of a metadata/source classifier whose final segment retains dotted nesting.
/// Physical nesting belongs to the JVM boundary; common name identities remain target-neutral.
fn classfile_nested_identity(internal: TypeName) -> TypeName {
    let segment = internal.segment_ref();
    if !segment.contains('.') {
        return internal;
    }
    let binary_segment = segment.replace('.', "$");
    internal.parent().map_or_else(
        || crate::types::type_name(&binary_segment),
        |parent| crate::types::type_name_child(parent, &binary_segment),
    )
}

/// Whether [`to_jvm_internal`] would rewrite this classifier. Classpath loading asks once per
/// class; erasure-table identity and the function-classifier family answer it without rendering.
pub(super) fn maps_to_distinct_jvm_internal(internal: TypeName) -> bool {
    if to_jvm_type_name(internal) != internal {
        return true;
    }
    match super::function_classifiers::classifier(internal) {
        Some(function) => function.is_reflective() || !function.is_suspend(),
        None => false,
    }
}

/// A signed primitive classifier in either spelling (`kotlin/Int`, `java/lang/Integer`). Unsigned
/// inline classes are their own wrappers and are not boxed JVM primitives.
pub fn is_boxed_primitive_classifier(internal: TypeName) -> bool {
    let ids = builtin_ids();
    ids.wrapper_prim.contains_key(&internal)
        || ids
            .prim_wrapper
            .get(&internal)
            .is_some_and(|(_, wrapped)| *wrapped != internal)
}

/// Inverse of [`to_jvm_internal`]: normalize a JVM built-in name read from a classpath signature to
/// the canonical Kotlin declaration in its erasure group. Read-only collection declarations are the
/// canonical source identity; mutable siblings remain ordinary Kotlin subtypes.
pub fn to_kotlin_internal(internal: &str) -> &str {
    ERASURE_GROUPS
        .iter()
        .find(|mapping| mapping.jvm_name == internal && mapping.maps_java_source_to_kotlin)
        .and_then(|mapping| mapping.kotlin_names.first().copied())
        .unwrap_or(internal)
}

/// Identity form of [`to_kotlin_internal`]. An already-interned classifier does not render or scan
/// the erasure table as text. `java/lang/Void` stays itself.
pub(super) fn to_kotlin_type_name(internal: TypeName) -> TypeName {
    builtin_ids()
        .source_to_kotlin
        .get(&internal)
        .copied()
        .unwrap_or(internal)
}

/// Whether `internal` is a JVM class that a Kotlin type reference names as the ordinary Java class
/// rather than as the Kotlin builtin it realizes: `java.lang.Object` written out declares `getClass`
/// and `wait` and `java.lang.Enum` declares `getDeclaringClass`, which `kotlin.Any` and `kotlin.Enum`
/// do not. Such a class keeps its own member names too (`java.lang.Number.intValue`).
pub(super) fn is_explicit_jvm_spelling(internal: TypeName) -> bool {
    builtin_ids().explicit_jvm_spellings.contains(&internal)
}

/// The classifier a Kotlin type reference denotes when it names `internal` from a classpath or an
/// alias target; see [`is_explicit_jvm_spelling`] for the classes that keep their JVM spelling.
pub(super) fn to_kotlin_source_type_name(internal: TypeName) -> TypeName {
    if builtin_ids().explicit_jvm_spellings.contains(&internal) {
        internal
    } else {
        to_kotlin_type_name(internal)
    }
}

fn primitive_wrapper(t: Ty) -> Option<(&'static str, TypeName)> {
    let scalar = t.scalar_value_repr()?;
    let internal = t.obj_internal()?;
    // The semantic type is the Kotlin classifier. JVM boxing is chosen here, at the backend
    // boundary, from that classifier identity; core never manufactures a wrapper type.
    if scalar == t || t.is_unsigned() {
        builtin_ids().prim_wrapper.get(&internal).copied()
    } else {
        None
    }
}

/// The JVM wrapper (box) class for a primitive `Ty` (`Int` → `java/lang/Integer`), or `None` for a
/// non-primitive. The spelling is the static table entry; [`wrapper_type_name`] is the interned
/// classifier for callers that keep the identity.
pub fn wrapper_internal(t: Ty) -> Option<&'static str> {
    primitive_wrapper(t).map(|(spelling, _)| spelling)
}

pub fn wrapper_type_name(t: Ty) -> Option<TypeName> {
    primitive_wrapper(t).map(|(_, id)| id)
}

#[cfg(test)]
mod tests {
    use super::{
        class_mapper_lite_descriptor, is_boxed_primitive_classifier,
        is_kotlin_collection_type_name, is_mapped_collection_face,
        jvm_collection_to_kotlin_type_name, jvm_to_kotlin_builtin_metadata_declarations,
        jvm_to_kotlin_builtin_metadata_name, kotlin_prim_to_wrapper,
        mapped_builtin_has_authoritative_kotlin_scope, mapped_builtin_is_java_serializable,
        mapped_collection, maps_to_distinct_jvm_internal, platform_flexible_upper_bound,
        to_jvm_classfile_type_name, to_jvm_internal, to_jvm_type_name, to_kotlin_internal,
        to_kotlin_source_type_name, to_kotlin_type_name, type_name_to_jvm_builtin_internal,
        wrapper_internal, wrapper_to_kotlin_prim_name, wrapper_type_name,
    };
    use crate::types::{type_name, CollectionKind, MappedCollection, Ty};

    #[test]
    fn class_mapper_lite_keeps_the_class_id_of_a_java_to_kotlin_only_mapping() {
        assert_eq!(
            class_mapper_lite_descriptor(type_name("kotlin/concurrent/atomics/AtomicReference")),
            "Lkotlin/concurrent/atomics/AtomicReference;"
        );
        assert_eq!(
            class_mapper_lite_descriptor(type_name("kotlin/collections/List")),
            "Ljava/util/List;"
        );
        assert_eq!(
            type_name_to_jvm_builtin_internal(type_name("kotlin/concurrent/atomics/AtomicInt")),
            Some("java/util/concurrent/atomic/AtomicInteger"),
            "the emitter still erases the Kotlin atomic to its Java class"
        );
    }

    /// Each collection group maps its read-only spellings to the read-only face and the rest to
    /// the mutable one; the platform interface is not a Kotlin collection face.
    #[test]
    fn collection_groups_publish_both_faces() {
        let faces = [
            "kotlin/collections/Iterable",
            "kotlin/collections/MutableIterable",
            "kotlin/collections/Map$Entry",
            "kotlin/collections/MutableMap$MutableEntry",
            "java/util/Map$Entry",
            "kotlin/String",
        ]
        .map(|name| mapped_collection(type_name(name)));
        let face = |kind, mutable| Some(MappedCollection { kind, mutable });
        assert_eq!(
            faces,
            [
                face(CollectionKind::Iterable, false),
                face(CollectionKind::Iterable, true),
                face(CollectionKind::MapEntry, false),
                face(CollectionKind::MapEntry, true),
                None,
                None,
            ]
        );
    }

    /// An explicit JVM spelling denotes the Kotlin declaration only where that declaration owns
    /// the JVM class's scope too; `java/lang/Object`, `java/lang/String`, `java/lang/Enum` and
    /// `java/lang/Number`, `java/lang/CharSequence`, `java/lang/Throwable`, `java/lang/Comparable`,
    /// `java/lang/Cloneable` and `java/lang/annotation/Annotation` stay the Java classes beside their Kotlin builtins.
    #[test]
    fn explicit_jvm_spelling_follows_scope_provenance() {
        let source = [
            "java/lang/Object",
            "java/lang/String",
            "java/lang/Enum",
            "java/lang/Number",
            "java/lang/CharSequence",
            "java/lang/Throwable",
            "java/lang/Comparable",
            "java/lang/Cloneable",
            "java/lang/annotation/Annotation",
            "java/util/List",
            "java/util/Map",
            "java/util/Collection",
            "java/lang/Void",
        ]
        .map(|name| to_kotlin_source_type_name(type_name(name)));
        assert_eq!(
            source,
            [
                "java/lang/Object",
                "java/lang/String",
                "java/lang/Enum",
                "java/lang/Number",
                "java/lang/CharSequence",
                "java/lang/Throwable",
                "java/lang/Comparable",
                "java/lang/Cloneable",
                "java/lang/annotation/Annotation",
                "kotlin/collections/List",
                "kotlin/collections/Map",
                "kotlin/collections/Collection",
                "java/lang/Void"
            ]
            .map(type_name)
        );
        assert_eq!(
            to_kotlin_type_name(type_name("java/util/Map")),
            type_name("kotlin/collections/Map")
        );
        assert_eq!(
            to_kotlin_type_name(type_name("java/lang/Object")),
            type_name("kotlin/Any")
        );
    }

    #[test]
    fn primitive_wrapper_table_is_single_source() {
        // The 8 Kotlin primitive internal names → their JVM wrappers.
        let pairs = [
            ("kotlin/Int", "java/lang/Integer", Ty::Int),
            ("kotlin/Long", "java/lang/Long", Ty::Long),
            ("kotlin/Short", "java/lang/Short", Ty::Short),
            ("kotlin/Byte", "java/lang/Byte", Ty::Byte),
            ("kotlin/Double", "java/lang/Double", Ty::Double),
            ("kotlin/Float", "java/lang/Float", Ty::Float),
            ("kotlin/Boolean", "java/lang/Boolean", Ty::Boolean),
            ("kotlin/Char", "java/lang/Character", Ty::Char),
        ];
        for (internal, wrapper, prim) in pairs {
            assert_eq!(kotlin_prim_to_wrapper(internal), Some(wrapper));
            assert_eq!(
                wrapper_to_kotlin_prim_name(type_name(wrapper)),
                Some(internal)
            );
            // The emit-only boxing in `to_jvm_internal` and the `Ty`-keyed `wrapper_internal` agree.
            assert_eq!(to_jvm_internal(internal), wrapper);
            assert_eq!(to_jvm_type_name(type_name(internal)), type_name(wrapper));
            assert_eq!(wrapper_internal(prim), Some(wrapper));
            assert_eq!(wrapper_type_name(prim), Some(type_name(wrapper)));
        }
        // Unsigned boxes to its own inline-class wrapper (`kotlin/UInt`), not a `java/lang/*`.
        assert_eq!(kotlin_prim_to_wrapper("kotlin/UByte"), Some("kotlin/UByte"));
        assert_eq!(
            kotlin_prim_to_wrapper("kotlin/UShort"),
            Some("kotlin/UShort")
        );
        assert_eq!(kotlin_prim_to_wrapper("kotlin/UInt"), Some("kotlin/UInt"));
        assert_eq!(kotlin_prim_to_wrapper("kotlin/ULong"), Some("kotlin/ULong"));
        assert_eq!(wrapper_internal(Ty::UByte), Some("kotlin/UByte"));
        assert_eq!(wrapper_internal(Ty::UShort), Some("kotlin/UShort"));
        assert_eq!(wrapper_internal(Ty::UInt), Some("kotlin/UInt"));
        assert_eq!(wrapper_internal(Ty::ULong), Some("kotlin/ULong"));
        assert_eq!(wrapper_type_name(Ty::UInt), Some(type_name("kotlin/UInt")));
        assert_eq!(
            wrapper_type_name(Ty::ULong),
            Some(type_name("kotlin/ULong"))
        );
        // Non-primitives have no wrapper.
        assert_eq!(kotlin_prim_to_wrapper("kotlin/String"), None);
        assert_eq!(kotlin_prim_to_wrapper("demo/Foo"), None);
        assert_eq!(wrapper_internal(Ty::String), None);
    }

    #[test]
    fn builtin_mapping_publishes_java_serializable_realizations() {
        let cases = [
            ("kotlin/String", true),
            ("kotlin/Throwable", true),
            ("kotlin/Number", true),
            ("kotlin/Enum", true),
            ("kotlin/Int", true),
            ("java/lang/Integer", true),
            ("kotlin/CharSequence", false),
            ("kotlin/collections/List", false),
            ("kotlin/UInt", false),
        ];
        assert_eq!(
            cases.map(|(name, _)| mapped_builtin_is_java_serializable(type_name(name))),
            cases.map(|(_, expected)| expected),
        );
    }

    #[test]
    fn classfile_classifier_identity_includes_computed_jvm_realizations() {
        let cases = [
            ("kotlin/Int", "java/lang/Integer"),
            ("kotlin/collections/MutableList", "java/util/List"),
            ("kotlin/Function1", "kotlin/jvm/functions/Function1"),
            ("kotlin/Function23", "kotlin/jvm/functions/FunctionN"),
            (
                "kotlin/coroutines/SuspendFunction0",
                "kotlin/jvm/functions/Function1",
            ),
            (
                "kotlin/coroutines/SuspendFunction1",
                "kotlin/jvm/functions/Function2",
            ),
            ("kotlin/reflect/KFunction2", "kotlin/reflect/KFunction"),
            (
                "kotlin/Int.Companion",
                "kotlin/jvm/internal/IntCompanionObject",
            ),
            ("sample/Outer.Inner", "sample/Outer$Inner"),
        ];
        for (semantic, physical) in cases {
            assert_eq!(
                to_jvm_classfile_type_name(type_name(semantic)),
                type_name(physical),
                "{semantic}"
            );
        }
    }

    #[test]
    fn collection_types_erase_to_jvm_at_emit() {
        // Read-only and mutable Kotlin collections both collapse to the single JVM interface here.
        assert_eq!(to_jvm_internal("kotlin/collections/List"), "java/util/List");
        assert_eq!(
            to_jvm_internal("kotlin/collections/MutableList"),
            "java/util/List"
        );
        assert_eq!(to_jvm_internal("kotlin/collections/Map"), "java/util/Map");
        assert_eq!(
            to_jvm_internal("kotlin/collections/MutableMap"),
            "java/util/Map"
        );
        assert_eq!(
            to_jvm_internal("kotlin/collections/MutableCollection"),
            "java/util/Collection"
        );
        // A user/JDK class passes through unchanged.
        assert_eq!(to_jvm_internal("demo/Foo"), "demo/Foo");
        assert_eq!(to_jvm_internal("java/util/List"), "java/util/List");
        assert_eq!(
            to_kotlin_internal("java/util/List"),
            "kotlin/collections/List"
        );
        assert_eq!(
            to_kotlin_internal("java/lang/Comparable"),
            "kotlin/Comparable"
        );
        assert_eq!(
            to_kotlin_internal("java/lang/Void"),
            "java/lang/Void",
            "a Java Void declaration is not Kotlin's bottom type"
        );
        assert_eq!(
            to_kotlin_type_name(type_name("java/util/List")),
            type_name("kotlin/collections/List")
        );
        assert_eq!(
            to_kotlin_type_name(type_name("java/lang/String")),
            type_name("kotlin/String")
        );
        assert_eq!(
            to_kotlin_type_name(type_name("java/util/Map$Entry")),
            type_name("kotlin/collections/Map.Entry")
        );
        let java_void = type_name("java/lang/Void");
        assert_eq!(to_kotlin_type_name(java_void), java_void);
        let user = type_name("demo/Foo");
        assert_eq!(to_kotlin_type_name(user), user);
        assert_eq!(to_jvm_internal("kotlin/Nothing"), "java/lang/Void");
        assert_eq!(
            jvm_collection_to_kotlin_type_name(type_name("java/util/List")),
            Some(type_name("kotlin/collections/List"))
        );
        assert_eq!(
            jvm_collection_to_kotlin_type_name(type_name("java/util/Map$Entry")),
            Some(type_name("kotlin/collections/Map.Entry"))
        );
        assert_eq!(
            jvm_collection_to_kotlin_type_name(type_name("demo/Foo")),
            None
        );
        assert!(is_kotlin_collection_type_name(type_name(
            "kotlin/collections/List"
        )));
        assert!(is_kotlin_collection_type_name(type_name(
            "kotlin/collections/MutableMap"
        )));
        assert!(is_kotlin_collection_type_name(type_name(
            "kotlin/collections/Map.Entry"
        )));
        assert!(!is_kotlin_collection_type_name(type_name("java/util/List")));
        assert!(!is_kotlin_collection_type_name(type_name("kotlin/String")));
        assert!(!is_kotlin_collection_type_name(type_name("demo/Foo")));
        for face in [
            "java/lang/Iterable",
            "java/util/List",
            "kotlin/collections/List",
            "kotlin/collections/MutableList",
            "kotlin/collections/Map.Entry",
        ] {
            assert!(is_mapped_collection_face(type_name(face)), "{face}");
        }
        for not_a_face in [
            "java/util/ArrayList",
            "kotlin/collections/UserList",
            "demo/Bag",
        ] {
            assert!(
                !is_mapped_collection_face(type_name(not_a_face)),
                "{not_a_face}"
            );
        }
    }

    #[test]
    fn distinct_jvm_mapping_follows_the_string_erasure() {
        for name in [
            "kotlin/Int",
            "kotlin/UInt",
            "kotlin/String",
            "java/lang/String",
            "kotlin/Any",
            "java/lang/Object",
            "java/lang/Void",
            "kotlin/Nothing",
            "kotlin/collections/List",
            "kotlin/collections/MutableList",
            "java/util/List",
            "kotlin/collections/Map$Entry",
            "kotlin/collections/Map.Entry",
            "kotlin/Function0",
            "kotlin/Function22",
            "kotlin/Function23",
            "kotlin/Function",
            "kotlin/FunctionX",
            "kotlin/coroutines/SuspendFunction1",
            "kotlin/reflect/KFunction1",
            "kotlin/reflect/KSuspendFunction0",
            "kotlin/reflect/KFunction",
            "kotlin/jvm/functions/Function1",
            "demo/Foo",
        ] {
            assert_eq!(
                maps_to_distinct_jvm_internal(type_name(name)),
                to_jvm_internal(name) != name,
                "{name}"
            );
        }
    }

    #[test]
    fn boxed_primitives_are_the_signed_kotlin_and_jvm_names() {
        for name in [
            "kotlin/Int",
            "kotlin/Long",
            "kotlin/Short",
            "kotlin/Byte",
            "kotlin/Char",
            "kotlin/Boolean",
            "kotlin/Float",
            "kotlin/Double",
            "java/lang/Integer",
            "java/lang/Long",
            "java/lang/Short",
            "java/lang/Byte",
            "java/lang/Character",
            "java/lang/Boolean",
            "java/lang/Float",
            "java/lang/Double",
        ] {
            assert!(is_boxed_primitive_classifier(type_name(name)), "{name}");
        }
        for name in [
            "kotlin/UInt",
            "kotlin/UByte",
            "kotlin/String",
            "java/lang/String",
            "kotlin/Any",
            "demo/Foo",
        ] {
            assert!(!is_boxed_primitive_classifier(type_name(name)), "{name}");
        }
    }

    #[test]
    fn semantic_function_classifier_erases_only_at_jvm_boundary() {
        assert_eq!(
            to_jvm_internal("kotlin/Function0"),
            "kotlin/jvm/functions/Function0"
        );
        assert_eq!(
            to_jvm_internal("kotlin/Function22"),
            "kotlin/jvm/functions/Function22"
        );
        assert_eq!(
            to_jvm_internal("kotlin/Function23"),
            "kotlin/jvm/functions/FunctionN"
        );
    }

    #[test]
    fn mapped_collection_flexible_upper_bound_uses_resolved_identity() {
        let arguments = [Ty::String, Ty::obj("kotlin/Any")];
        let mutable = Ty::obj_args("kotlin/collections/MutableMap", &arguments);
        assert_eq!(
            platform_flexible_upper_bound(mutable),
            Ty::obj_args("kotlin/collections/Map", &arguments)
        );

        let read_only = Ty::obj_args("kotlin/collections/Map", &arguments);
        assert_eq!(platform_flexible_upper_bound(read_only), read_only);
        let unrelated = Ty::obj("example/MutableMap");
        assert_eq!(platform_flexible_upper_bound(unrelated), unrelated);
    }

    #[test]
    fn builtin_metadata_owner_unifies_collection_and_mapped_class_lookups() {
        assert_eq!(
            jvm_to_kotlin_builtin_metadata_name(type_name("java/util/List")),
            Some(type_name("kotlin/collections/List"))
        );
        assert_eq!(
            jvm_to_kotlin_builtin_metadata_name(type_name("java/lang/CharSequence")),
            Some(type_name("kotlin/CharSequence"))
        );
        assert_eq!(
            jvm_to_kotlin_builtin_metadata_name(type_name("java/lang/String")),
            Some(type_name("kotlin/String")),
            "the canonical inverse covers mapped classes without Kotlin-only member tables too"
        );
        assert_eq!(
            jvm_to_kotlin_builtin_metadata_name(type_name("java/lang/Cloneable")),
            Some(type_name("kotlin/Cloneable")),
            "interface classification must come from metadata, not a curated name subset"
        );
        assert_eq!(
            jvm_to_kotlin_builtin_metadata_name(type_name("demo/Foo")),
            None
        );
        assert_eq!(
            jvm_to_kotlin_builtin_metadata_declarations(type_name("java/util/Collection")),
            &[
                type_name("kotlin/collections/Collection"),
                type_name("kotlin/collections/MutableCollection"),
            ],
            "a physical collection owner represents both authoritative Kotlin declarations"
        );
    }

    #[test]
    fn builtin_scope_provenance_is_part_of_the_erasure_mapping() {
        // Collections and String take their source API from the Kotlin declaration. Other mapped
        // classes retain a joined JVM scope.
        assert!(mapped_builtin_has_authoritative_kotlin_scope(type_name(
            "kotlin/String"
        )));
        assert!(mapped_builtin_has_authoritative_kotlin_scope(type_name(
            "kotlin/collections/List"
        )));
        assert!(mapped_builtin_has_authoritative_kotlin_scope(type_name(
            "kotlin/collections/MutableMap"
        )));
        assert!(!mapped_builtin_has_authoritative_kotlin_scope(type_name(
            "kotlin/CharSequence"
        )));
        assert!(!mapped_builtin_has_authoritative_kotlin_scope(type_name(
            "kotlin/Throwable"
        )));
        assert!(!mapped_builtin_has_authoritative_kotlin_scope(type_name(
            "example/UserType"
        )));
    }

    #[test]
    fn the_class_mapper_matches_kotlinc_table() {
        let mapped = |name| super::class_mapper_lite_descriptor(type_name(name));
        assert_eq!(mapped("kotlin/Int"), "I");
        assert_eq!(mapped("kotlin/IntArray"), "[I");
        assert_eq!(mapped("kotlin/UInt"), "Lkotlin/UInt;");
        assert_eq!(mapped("kotlin/UIntArray"), "Lkotlin/UIntArray;");
        assert_eq!(mapped("kotlin/collections/MutableList"), "Ljava/util/List;");
        assert_eq!(
            mapped("kotlin/collections/MutableMap.MutableEntry"),
            "Ljava/util/Map$Entry;"
        );
        assert_eq!(
            mapped("kotlin/Function22"),
            "Lkotlin/jvm/functions/Function22;"
        );
        assert_eq!(mapped("kotlin/Function23"), "Lkotlin/Function23;");
        assert_eq!(
            mapped("kotlin/reflect/KFunction1"),
            "Lkotlin/reflect/KFunction;"
        );
        assert_eq!(
            mapped("kotlin/reflect/KSuspendFunction0"),
            "Lkotlin/reflect/KSuspendFunction0;"
        );
        assert_eq!(
            mapped("kotlin/Boolean.Companion"),
            "Lkotlin/Boolean$Companion;"
        );
        assert_eq!(
            mapped("kotlin/Int.Companion"),
            "Lkotlin/jvm/internal/IntCompanionObject;"
        );
        assert_eq!(mapped("app/Outer.Inner"), "Lapp/Outer$Inner;");
        assert_eq!(
            super::class_mapper_lite_nothing_descriptor(),
            "Ljava/lang/Void;"
        );
        assert_eq!(
            super::class_mapper_lite_function_descriptor(1, true),
            "Lkotlin/coroutines/SuspendFunction1;"
        );
    }
}
