//! Select and emit one complete serializer for a property element type.

use super::constructed_standard_serializers::constructed_standard_serializer;
use super::type_argument_serializers::named_serializer;
use super::type_parameter_serializers::TypeParameterSerializers;
use super::{
    build_contextual_property_serializer, class_ty, generated_serializer_accessor, is_nullable,
    kserializer_of, serializer_of_name, type_is_contextual, wrap_nullable_serializer,
    KSERIALIZER_FQ,
};
use crate::ir::Spelled;
use crate::ir::{ClassId, ExprId, IrExpr, IrFile, IrTypeOp};
use crate::plugins::PluginContext;

use super::{ExternalSerializer, PolymorphicBase};
use crate::libraries::function_classifiers::function_classifier_identity;
use crate::types::{type_name, Ty, TyKind, TypeName};

#[derive(Clone)]
pub(super) enum ElementSerializerPlan {
    Generated {
        classifier: TypeName,
        arguments: Vec<ElementSerializerPlan>,
    },
    ConstructedStandard {
        serializer: TypeName,
        arguments: Vec<ElementSerializerPlan>,
    },
    /// The plan of a non-null type's serializer, and that type.
    Nullable(Box<ElementSerializerPlan>, Ty),
    /// A reference `Array<E>`: `ReferenceArraySerializer(E::class, <E's serializer>)`. The class
    /// operand is the element's checked type, which the backend realizes as its boxed class token.
    ReferenceArray {
        element: Ty,
        serializer: Box<ElementSerializerPlan>,
    },
    /// A contextual property's or file-contextual element's serializer: `ContextualSerializer(T::class,
    /// <fallback>, [<type argument serializers>])`, the fallback being `T`'s own serializer when it
    /// has one.
    ContextualProperty {
        classifier: TypeName,
        fallback: Option<Box<ElementSerializerPlan>>,
        arguments: Vec<ElementSerializerPlan>,
    },
    Polymorphic(TypeName),
    /// A `@Serializable object`: `ObjectSerializer(<serial name>, <object>.INSTANCE, [])`.
    Object {
        object: TypeName,
        serial_name: crate::kt_string::KtString,
        serial_info_unsupported: bool,
    },
    LocalSingleton(ClassId),
    /// An enum that is not `@Serializable`: its serializer is built at the use site.
    PlainEnum(super::enum_serializer::PlainEnumSerializer),
    ExternalSingleton(TypeName),
    /// A serializer class a type-use `@Serializable(with = …)` names, built through the exact
    /// primary constructor the frontend selected for this annotated type shape.
    Constructed {
        construction: crate::ir::IrCustomSerializerConstruction,
        arguments: Vec<ElementSerializerPlan>,
    },
    /// A class type parameter's serializer, as the running code holds it.
    TypeParameter(super::type_parameter_serializers::TypeParameterSerializer),
    /// A classifier declared outside this file whose serializer its companion's generated
    /// `serializer(…)` returns, called with one argument serializer per type parameter.
    ExternalCompanion {
        classifier: TypeName,
        companion: TypeName,
        arguments: Vec<ElementSerializerPlan>,
    },
    Builtin(TypeName),
}

/// The type requires a child-cache slot, but no complete serializer plan can be selected for it.
/// Keeping this distinct from `Ok(None)` prevents an invalid cached element from being silently
/// reclassified as an uncached one.
pub(super) struct UnderivableChildCacheElement;

/// Select the one serializer plan a child-cache slot will emit.
///
/// `Ok(None)` means the type does not use the cache. `Err` means it does require a cache (a
/// constructed standard type or same-file enum), but its complete serializer is underivable. The
/// cache builder publishes that invalid state as an unsupported residual rather than trying an
/// uncached path.
pub(super) fn child_cache_element_plan(
    ir: &IrFile,
    ctx: &PluginContext,
    ty: &Ty,
    declared: Option<TypeName>,
    annotated: &Spelled,
) -> Result<Option<ElementSerializerPlan>, UnderivableChildCacheElement> {
    // A static cache cannot hold a serializer built from an instance's type-parameter serializers;
    // kotlinc builds such an element in `childSerializers` itself.
    if ty.mentions_ty_param() {
        return Ok(None);
    }
    // A serializer the property or its type names decides by its own construction, whatever the
    // type is: kotlinc caches a serializer class and reads an object where it is used.
    if let Some(serializer) = declared {
        if has_star_projected_argument(*ty) {
            return Ok(None);
        }
        let plan = declared_serializer_plan(
            ir,
            ctx,
            serializer,
            ty,
            TypeParameterSerializers::NONE,
            annotated,
        )
        .ok_or(UnderivableChildCacheElement)?;
        let singleton = matches!(
            plan,
            ElementSerializerPlan::LocalSingleton(_) | ElementSerializerPlan::ExternalSingleton(_)
        );
        return Ok((!singleton).then_some(plan));
    }
    // A function type's serializer is a constructed instance, cached like any interface's.
    if matches!(ty.non_null().kind(), TyKind::Fun(_)) {
        return element_serializer_plan_in(ir, ctx, ty, TypeParameterSerializers::NONE, annotated)
            .map(Some)
            .ok_or(UnderivableChildCacheElement);
    }
    let Some(classifier) = ty.kotlin_class_internal() else {
        return Ok(None);
    };
    // kotlinc builds the serializer of a type whose own argument is a star projection (`Box<*>`)
    // in `childSerializers` itself; a star projection deeper in the type (`List<Box<*>>`) is
    // cached as its outer serializer is.
    if has_star_projected_argument(*ty) {
        return Ok(None);
    }
    // kotlinc caches every element whose serializer is a constructed instance rather than a
    // singleton: a standard serializer's, an enum's, an object's `ObjectSerializer`, a generic
    // class's generated serializer, a sealed or abstract class's runtime serializer, or an external
    // companion's accessor.
    let cacheable = constructed_standard_serializer(classifier).is_some()
        || is_reference_array(classifier)
        || ir
            .classes
            .iter()
            .any(|class| class.fq_name_id() == classifier && class.is_enum)
        || super::cached_serializer::local_serializable_object(ir, ctx, classifier).is_some()
        || super::cached_serializer::local_generic_serializable_class(ir, ctx, classifier)
        || super::cached_serializer::local_polymorphic_serializable_class(ir, ctx, classifier)
        || is_local_interface(ir, classifier)
        || constructs_custom_serializer(ir, classifier)
        || matches!(
            ctx.external_serializer(classifier),
            Some(
                ExternalSerializer::Object { .. }
                    | ExternalSerializer::Companion { .. }
                    | ExternalSerializer::Polymorphic
                    | ExternalSerializer::PlainEnum { .. }
            )
        );
    if !cacheable {
        return Ok(None);
    }
    element_serializer_plan_in(ir, ctx, ty, TypeParameterSerializers::NONE, annotated)
        .map(Some)
        .ok_or(UnderivableChildCacheElement)
}

/// Whether one of `ty`'s own type arguments is a star projection.
fn has_star_projected_argument(ty: Ty) -> bool {
    matches!(ty.non_null().kind(), TyKind::Obj(_, arguments)
        if arguments.iter().any(|argument| matches!(argument.kind(), TyKind::StarProjection(_))))
}

/// An interface declared in this file: with no serializer of its own it is serialized as
/// `PolymorphicSerializer(<interface>::class, [])`, a constructed instance kotlinc caches like the
/// external interface's.
fn is_local_interface(ir: &IrFile, classifier: TypeName) -> bool {
    ir.classes
        .iter()
        .any(|class| class.fq_name_id() == classifier && class.is_interface)
}

pub(super) fn is_reference_array(classifier: TypeName) -> bool {
    classifier == type_name("kotlin/Array")
}

/// Whether `classifier` is declared in this file with a `@Serializable(with = …)` naming a
/// serializer CLASS the frontend selected a constructor for: its generated accessor constructs
/// that serializer on every call.
fn constructs_custom_serializer(ir: &IrFile, classifier: TypeName) -> bool {
    ir.custom_serializer_constructions.contains_key(&classifier)
}

/// Preserve an element whose required serializer could not be emitted as an explicit plugin-owned
/// residual. A literal `null` would turn the invalid state into bytecode and defer the failure to
/// the serialization runtime; an unhandled placeholder makes every backend decline the file.
pub(super) fn unsupported_element_serializer(ir: &mut IrFile, ty: Ty) -> ExprId {
    ir.add_expr(IrExpr::PluginPlaceholder {
        plugin: "serialization",
        kind: "element-serializer",
        exprs: Vec::new(),
        data: ty.kotlin_class_internal().into_iter().collect(),
        types: vec![ty],
    })
}

#[derive(Clone, Copy)]
struct BuiltinSerializer {
    classifier: TypeName,
    serializer: TypeName,
    requires_runtime_declaration: bool,
}

fn builtin_serializers() -> &'static [BuiltinSerializer] {
    static SERIALIZERS: std::sync::OnceLock<Box<[BuiltinSerializer]>> = std::sync::OnceLock::new();
    SERIALIZERS.get_or_init(|| {
        [
            (
                "kotlin/String",
                "kotlinx/serialization/internal/StringSerializer",
                false,
            ),
            (
                "kotlin/Int",
                "kotlinx/serialization/internal/IntSerializer",
                false,
            ),
            (
                "kotlin/Long",
                "kotlinx/serialization/internal/LongSerializer",
                false,
            ),
            (
                "kotlin/Boolean",
                "kotlinx/serialization/internal/BooleanSerializer",
                false,
            ),
            (
                "kotlin/Double",
                "kotlinx/serialization/internal/DoubleSerializer",
                false,
            ),
            (
                "kotlin/Float",
                "kotlinx/serialization/internal/FloatSerializer",
                false,
            ),
            (
                "kotlin/Char",
                "kotlinx/serialization/internal/CharSerializer",
                false,
            ),
            (
                "kotlin/Byte",
                "kotlinx/serialization/internal/ByteSerializer",
                false,
            ),
            (
                "kotlin/Short",
                "kotlinx/serialization/internal/ShortSerializer",
                false,
            ),
            (
                "kotlin/UByte",
                "kotlinx/serialization/internal/UByteSerializer",
                false,
            ),
            (
                "kotlin/UShort",
                "kotlinx/serialization/internal/UShortSerializer",
                false,
            ),
            (
                "kotlin/UInt",
                "kotlinx/serialization/internal/UIntSerializer",
                false,
            ),
            (
                "kotlin/ULong",
                "kotlinx/serialization/internal/ULongSerializer",
                false,
            ),
            (
                "kotlin/UByteArray",
                "kotlinx/serialization/internal/UByteArraySerializer",
                false,
            ),
            (
                "kotlin/UShortArray",
                "kotlinx/serialization/internal/UShortArraySerializer",
                false,
            ),
            (
                "kotlin/UIntArray",
                "kotlinx/serialization/internal/UIntArraySerializer",
                false,
            ),
            (
                "kotlin/ULongArray",
                "kotlinx/serialization/internal/ULongArraySerializer",
                false,
            ),
            (
                "kotlin/Unit",
                "kotlinx/serialization/internal/UnitSerializer",
                false,
            ),
            (
                "kotlin/CharArray",
                "kotlinx/serialization/internal/CharArraySerializer",
                false,
            ),
            (
                "kotlin/DoubleArray",
                "kotlinx/serialization/internal/DoubleArraySerializer",
                false,
            ),
            (
                "kotlin/FloatArray",
                "kotlinx/serialization/internal/FloatArraySerializer",
                false,
            ),
            (
                "kotlin/LongArray",
                "kotlinx/serialization/internal/LongArraySerializer",
                false,
            ),
            (
                "kotlin/IntArray",
                "kotlinx/serialization/internal/IntArraySerializer",
                false,
            ),
            (
                "kotlin/ShortArray",
                "kotlinx/serialization/internal/ShortArraySerializer",
                false,
            ),
            (
                "kotlin/ByteArray",
                "kotlinx/serialization/internal/ByteArraySerializer",
                false,
            ),
            (
                "kotlin/BooleanArray",
                "kotlinx/serialization/internal/BooleanArraySerializer",
                false,
            ),
            (
                "kotlin/uuid/Uuid",
                "kotlinx/serialization/internal/UuidSerializer",
                true,
            ),
            (
                "kotlin/time/Instant",
                "kotlinx/serialization/internal/InstantSerializer",
                true,
            ),
            (
                "kotlin/time/Duration",
                "kotlinx/serialization/internal/DurationSerializer",
                true,
            ),
        ]
        .into_iter()
        .map(
            |(classifier, serializer, requires_runtime_declaration)| BuiltinSerializer {
                classifier: type_name(classifier),
                serializer: type_name(serializer),
                requires_runtime_declaration,
            },
        )
        .collect::<Vec<_>>()
        .into_boxed_slice()
    })
}

/// Builtin serializers that are NOT in every supported kotlinx.serialization artifact. The plugin
/// context probes these stable identities against the active classpath; a mapping to one of them is
/// only usable when the probe found it.
pub(crate) fn runtime_dependent_serializers() -> impl Iterator<Item = TypeName> {
    builtin_serializers()
        .iter()
        .filter(|entry| entry.requires_runtime_declaration)
        .map(|entry| entry.serializer)
}

pub(super) fn builtin_element_key(ty: &Ty) -> Option<TypeName> {
    let classifier = match ty.non_null() {
        Ty::Int => type_name("kotlin/Int"),
        Ty::Long => type_name("kotlin/Long"),
        Ty::Boolean => type_name("kotlin/Boolean"),
        Ty::Double => type_name("kotlin/Double"),
        Ty::Float => type_name("kotlin/Float"),
        Ty::Char => type_name("kotlin/Char"),
        Ty::Byte => type_name("kotlin/Byte"),
        Ty::Short => type_name("kotlin/Short"),
        Ty::String => type_name("kotlin/String"),
        Ty::Unit => type_name("kotlin/Unit"),
        semantic => semantic.kotlin_class_internal()?,
    };
    builtin_serializers()
        .iter()
        .any(|entry| entry.classifier == classifier)
        .then_some(classifier)
}

fn builtin_element_serializer(ty: &Ty) -> Option<BuiltinSerializer> {
    let classifier = builtin_element_key(ty)?;
    builtin_serializers()
        .iter()
        .find(|entry| entry.classifier == classifier)
        .copied()
}

/// If `ty` names a `@JvmInline value class` defined in this IR, its TERMINAL underlying type — how
/// krusty represents a value-class-typed field/value. Recurses through a value-class chain
/// (`A(val b: B)`, `B(val i: Int)` → `Int`), depth-bounded against a malformed cycle. `None` for any
/// type that isn't (transitively) a value class.
/// Select one complete serializer plan without mutating IR. Applicability checks and expression
/// construction consume this same decision, so they cannot drift into parallel overload systems.
#[cfg(test)]
pub(super) fn element_serializer_plan(
    ir: &IrFile,
    ctx: &PluginContext,
    ty: &Ty,
) -> Option<ElementSerializerPlan> {
    element_serializer_plan_in(ir, ctx, ty, TypeParameterSerializers::NONE, Spelled::NONE)
}

/// [`element_serializer_plan`] where the class type parameters in `scope` have serializers: an
/// element of such a parameter's type reads the one its `$serializer` was constructed with.
/// `annotated` is `ty`'s checked declared spelling: a `@Serializable(with = S::class)` it records
/// on `ty` or on a type argument inside it (`List<@Serializable(with = S::class) Item>`) replaces
/// the serializer that type's own declaration would select.
pub(super) fn element_serializer_plan_in(
    ir: &IrFile,
    ctx: &PluginContext,
    ty: &Ty,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
) -> Option<ElementSerializerPlan> {
    serializer_plan(ir, ctx, ty, scope, annotated, FileContextual::Applies)
}

/// Whether the file's `@UseContextualSerialization` decides the serializer of the type being
/// planned. It does not for a contextual property's fallback, which is the type's OWN serializer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FileContextual {
    Applies,
    Ignored,
}

/// The child-cache slot of a contextual property of type `ty`: `@Contextual`, or a type the file's
/// `@UseContextualSerialization` names. kotlinc caches it as
/// `ContextualSerializer(T::class, <T's own serializer or null>, [<T's type argument serializers>])`,
/// the fallback nullable when the property is.
/// `Ok(None)` when the type mentions a class type parameter, which a static cache cannot hold.
pub(super) fn contextual_property_plan(
    ir: &IrFile,
    ctx: &PluginContext,
    ty: &Ty,
    annotated: &Spelled,
) -> Result<Option<ElementSerializerPlan>, UnderivableChildCacheElement> {
    if ty.mentions_ty_param() {
        return Ok(None);
    }
    contextual_property_plan_in(ir, ctx, ty, TypeParameterSerializers::NONE, annotated)
        .map(Some)
        .ok_or(UnderivableChildCacheElement)
}

/// Select a contextual property's complete serializer in code that can read the generic
/// `$serializer` instance's type-parameter serializer fields. Unlike the static child cache, this
/// plan can retain those fields as the contextual serializer's fallback and type arguments.
fn contextual_property_plan_in(
    ir: &IrFile,
    ctx: &PluginContext,
    ty: &Ty,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
) -> Option<ElementSerializerPlan> {
    let nn = ty.non_null();
    let (classifier, type_arguments) = classifier_and_arguments(nn, annotated)?;
    let fallback =
        serializer_plan(ir, ctx, &nn, scope, annotated, FileContextual::Ignored).map(|own| {
            // A nullable property's fallback is its type's serializer made nullable.
            Box::new(if ty.is_nullable() {
                ElementSerializerPlan::Nullable(Box::new(own), nn)
            } else {
                own
            })
        });
    let arguments = type_arguments
        .into_iter()
        .map(|(argument, annotated)| {
            type_argument_serializer_plan(ir, ctx, &argument, scope, annotated)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ElementSerializerPlan::ContextualProperty {
        classifier,
        fallback,
        arguments,
    })
}

/// The classifier a non-null type names and its type arguments, each with its spelling. A function
/// type names the interface of its arity, and its arguments are its parameters, then its result.
fn classifier_and_arguments(
    ty: Ty,
    annotated: &Spelled,
) -> Option<(TypeName, Vec<(Ty, &Spelled)>)> {
    let TyKind::Fun(shape) = ty.kind() else {
        let arguments = ty
            .type_args()
            .iter()
            .enumerate()
            .map(|(ordinal, argument)| (*argument, annotated.arg(ordinal)))
            .collect();
        return Some((ty.kotlin_class_internal()?, arguments));
    };
    let mut arguments: Vec<(Ty, &Spelled)> = shape
        .params
        .iter()
        .enumerate()
        .map(|(ordinal, parameter)| (*parameter, annotated.arg(ordinal)))
        .collect();
    let result = annotated.function_result(shape.params.len(), shape.suspend);
    arguments.push((shape.ret, result));
    Some((
        function_classifier_identity(shape.params.len(), shape.suspend),
        arguments,
    ))
}

fn serializer_plan(
    ir: &IrFile,
    ctx: &PluginContext,
    ty: &Ty,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
    file_contextual: FileContextual,
) -> Option<ElementSerializerPlan> {
    let nn = ty.non_null();
    // A serializer the type itself is annotated with wins over everything the type's own
    // declaration would select, including a type parameter's supplied serializer.
    if let Some(custom) = named_serializer(annotated) {
        return declared_serializer_plan(ir, ctx, custom, ty, scope, annotated);
    }
    // A type parameter's serializer is the one supplied for it, never its bound's: `T : Base`
    // holds whatever subtype the caller serialized. Outside a scope that supplies one, there is
    // none to use.
    if let Some(identity) = nn.ty_param_name() {
        return scope
            .serializer(identity)
            .map(ElementSerializerPlan::TypeParameter);
    }
    // A type written `@Contextual T` is served by the run-time `SerializersModule`, whatever kind
    // of type `T` is. The fallback `ContextualSerializer` keeps is the type's own serializer, which
    // is planned without this marker.
    if file_contextual == FileContextual::Applies
        && super::type_argument_serializers::is_contextual_spelling(annotated)
    {
        return contextual_property_plan_in(ir, ctx, ty, scope, annotated);
    }
    // A function type is the interface of its arity, so it dispatches openly like any other
    // interface, unless the file declares that interface contextual.
    if let TyKind::Fun(shape) = nn.kind() {
        let classifier = function_classifier_identity(shape.params.len(), shape.suspend);
        if file_contextual == FileContextual::Applies && type_is_contextual(ctx, ir, classifier) {
            return contextual_property_plan_in(ir, ctx, ty, scope, annotated);
        }
        return Some(ElementSerializerPlan::Polymorphic(classifier));
    }
    // `Unit` is not spelled as a classifier in `Ty`; its serializer is the runtime's own.
    if nn == Ty::Unit {
        return builtin_element_serializer(&nn)
            .map(|builtin| ElementSerializerPlan::Builtin(builtin.serializer));
    }
    // Include de-erased primitives/`String` (`List<Int>` element `Ty::Int`): they own no `Obj` internal
    // name but DO have a builtin element serializer (resolved at the tail via `builtin_element_serializer`).
    // The old `obj_internal()` guard returned `None` for them, leaving a null child serializer → runtime NPE.
    let fq_name = ty.kotlin_class_internal()?;
    let type_args = nn.type_args();
    // A sealed or abstract `@Serializable` class has NO `$serializer` (its `serializer()` returns a
    // runtime `SealedClassSerializer` or `PolymorphicSerializer`); a field of that type uses
    // `Class.serializer(…)` directly. Requires the generated `serializer()` accessor (i.e. the
    // class IS `@Serializable`) — else a plain sealed type would call a non-existent method. A
    // generic sealed class is given its type arguments' serializers; kotlinc hands a generic
    // abstract class's accessor a `UnitSerializer` for each type parameter, since a
    // `PolymorphicSerializer` never reads them.
    if let Some(base) = ir.classes.iter().find(|c| {
        c.fq_name_id() == fq_name
            && (c.is_sealed || super::cached_serializer::is_polymorphic_base(c))
    }) {
        let arity = base.type_params.len();
        let is_sealed = base.is_sealed;
        if generated_serializer_accessor(ir, fq_name, arity).is_some() {
            let mut arguments = Vec::with_capacity(arity);
            for index in 0..arity {
                arguments.push(polymorphic_base_argument_plan(
                    ir, ctx, type_args, index, is_sealed, scope, annotated,
                )?);
            }
            return Some(ElementSerializerPlan::Generated {
                classifier: fq_name,
                arguments,
            });
        }
    }
    // An element whose TYPE the file declares contextual (`@file:UseContextualSerialization`)
    // serializes through the same `ContextualSerializer(T::class, fallback, [type arguments])` a
    // property of that type does. The property-level rule cannot see this one: the contextual type
    // appears only as a collection's element (`List<FlexibleMap>`).
    if file_contextual == FileContextual::Applies && type_is_contextual(ctx, ir, fq_name) {
        return contextual_property_plan_in(ir, ctx, ty, scope, annotated);
    }
    // A `@Serializable object` has no `$serializer` either: its serializer is an `ObjectSerializer`
    // over its `INSTANCE`, which kotlinc constructs at the use site.
    if let Some(object) = super::cached_serializer::local_serializable_object(ir, ctx, fq_name) {
        return Some(ElementSerializerPlan::Object {
            object: fq_name,
            serial_name: super::annotations::class_serial_name(ir, object),
            serial_info_unsupported: super::annotations::class_has_serial_info(ctx, ir, object),
        });
    }
    // A `@Serializable` ENUM element has no `$serializer` class of its own: kotlinc's accessor builds
    // the serializer at run time (`createSimpleEnumSerializer`/`createAnnotatedEnumSerializer`), so an
    // element reads it through the enum's own `serializer()` — `Level.Companion.serializer()`. The
    // accessor's presence is what proves the enum is `@Serializable`.
    if ir
        .classes
        .iter()
        .any(|c| c.fq_name_id() == fq_name && c.is_enum)
        && generated_serializer_accessor(ir, fq_name, 0).is_some()
    {
        return Some(ElementSerializerPlan::Generated {
            classifier: fq_name,
            arguments: Vec::new(),
        });
    }
    // An enum that is NOT `@Serializable` has no accessor to read: kotlinc builds its serializer
    // here, with the same runtime factory a `@Serializable` enum's accessor calls.
    if let Some(plain) = super::enum_serializer::local_plain_enum_serializer(ir, ctx, fq_name) {
        return Some(ElementSerializerPlan::PlainEnum(plain));
    }
    // A reference array serializes through a `ReferenceArraySerializer` over its element's class
    // and serializer. A type-parameter element has no class literal of its own to supply.
    if is_reference_array(fq_name) {
        let [argument] = type_args else {
            return None;
        };
        let element = readable_type_argument(argument)?;
        if element.non_null().ty_param_name().is_some() {
            return None;
        }
        let serializer = type_argument_serializer_plan(ir, ctx, argument, scope, annotated.arg(0))?;
        return Some(ElementSerializerPlan::ReferenceArray {
            element: element.non_null(),
            serializer: Box::new(serializer),
        });
    }
    // A constructed standard type (`List<T>`, `Pair<A, B>`, `Map.Entry<K, V>`, …) serializes
    // through the runtime serializer selected for its classifier. Its operands come from every
    // checked semantic type argument; the classifier-to-serializer ABI table owns no arity fact.
    if let Some(serializer) = constructed_standard_serializer(fq_name) {
        if type_args.is_empty() {
            return None;
        }
        let arguments = type_args
            .iter()
            .enumerate()
            .map(|(index, argument)| {
                type_argument_serializer_plan(ir, ctx, argument, scope, annotated.arg(index))
            })
            .collect::<Option<Vec<_>>>()?;
        return Some(ElementSerializerPlan::ConstructedStandard {
            serializer,
            arguments,
        });
    }
    // A field with OPEN-polymorphic dispatch serializes via `PolymorphicSerializer(<type>::class)`
    // (descriptor serialName `kotlinx.serialization.Polymorphic<T>`), not a generated `$serializer`. Two
    // cases (both non-sealed; a sealed type took the SealedClassSerializer branch above): (a) an INTERFACE
    // type (`InterfaceMultiple<*,*>`) — kotlinx's default for an interface property, no `@Serializable`
    // needed; (b) an ABSTRACT `@Serializable` class (`Poly`/`Poly<*>`) — gated on the generated
    // `serializer()` accessor so a plain abstract base isn't mis-serialized.
    // Scope: matches only a FILE-DECLARED class in `ir.classes`. A stdlib collection interface
    // (`kotlin/collections/List`, …) is not an `ir.classes` entry, so it never lands here — it keeps its
    // builtin/None handling below (a `List` field has no element serializer yet → a clean `null`).
    // An INTERFACE is open-polymorphic whether or not it is `sealed` here: a `@Serializable` SEALED
    // interface was already claimed by the SealedClassSerializer branch above (which requires the
    // `serializer()` accessor), so only a plain interface or a NON-`@Serializable` sealed interface
    // reaches this — both serialize as `PolymorphicSerializer` (kind OPEN). An abstract CLASS still
    // requires the `serializer()` accessor and must not be sealed (a sealed class took the branch above).
    if ir.classes.iter().any(|c| {
        c.fq_name_id() == fq_name
            && (c.is_interface
                || (c.is_abstract
                    && !c.is_sealed
                    // `@Serializable` ⇒ a `serializer()` accessor exists — on the class itself (sealed/
                    // enum/custom) OR relocated to its `Companion` (a plain data/abstract class).
                    && (c.companion_class.is_some()
                        || c.methods
                            .iter()
                            .any(|&m| ir.functions[m as usize].name == "serializer"))))
    }) {
        return Some(ElementSerializerPlan::Polymorphic(fq_name));
    }
    let serializer_name = fq_name.nested_child("$serializer");
    if let Some(sid) = ir
        .classes
        .iter()
        .position(|c| c.fq_name_id() == serializer_name)
    {
        // The declared type-parameter count comes from the BASE class (the `$serializer` is erased).
        let n_tp = ir
            .classes
            .iter()
            .find(|c| c.fq_name_id() == fq_name)
            .map(|c| c.type_params.len())
            .unwrap_or(0);
        if n_tp == 0 {
            return Some(ElementSerializerPlan::LocalSingleton(sid as ClassId));
        }
        // Generic: `Foo.serializer(<arg serializer>…)`, each type argument's serializer derived
        // recursively. A star projection carries its checked readable upper bound separately from
        // an explicit `out` projection, so consume that semantic read type directly.
        // An in-projection has no readable element type from which a serializer can be derived.
        let mut arguments = Vec::with_capacity(n_tp);
        for (index, argument) in type_args.iter().take(n_tp).enumerate() {
            arguments.push(type_argument_serializer_plan(
                ir,
                ctx,
                argument,
                scope,
                annotated.arg(index),
            )?);
        }
        if arguments.len() != n_tp {
            return None;
        }
        return Some(ElementSerializerPlan::Generated {
            classifier: fq_name,
            arguments,
        });
    }
    // A class this file DECLARES may name its own serializer with a class-level
    // `@Serializable(with = X::class)`. It then has no generated `$serializer` (the accessor branch
    // in `generate_declarations` handles the class itself), so the `$serializer` lookup above finds
    // nothing, and `external_serializer` deliberately covers only types this compilation does NOT
    // declare. Without this arm a same-file annotated class was underivable as an element while the
    // IDENTICAL class in a sibling file resolved through the external map — the reverse of what the
    // file split would suggest. Read the class's own `with =` here, exactly as its accessor does.
    if let Some(class_id) = ir
        .classes
        .iter()
        .position(|class| class.fq_name_id() == fq_name)
    {
        if let Some(custom) = super::annotations::custom_serializer_of(ctx, ir, class_id as ClassId)
        {
            // An `object` serializer is reachable as a singleton.
            if let Some(serializer_id) = ir
                .classes
                .iter()
                .position(|class| class.fq_name_id() == custom && class.is_object)
            {
                return Some(ElementSerializerPlan::LocalSingleton(
                    serializer_id as ClassId,
                ));
            }
            // A serializer CLASS is never constructed at a use site: kotlinc calls the class's own
            // generated `serializer(…)` accessor with one argument serializer per type argument,
            // and that accessor constructs the class through the frontend-selected constructor.
            // Without a selected constructor the frontend rejected the class, so the element stays
            // underivable.
            if constructs_custom_serializer(ir, fq_name)
                && generated_serializer_accessor(ir, fq_name, type_args.len()).is_some()
            {
                let arguments = type_args
                    .iter()
                    .enumerate()
                    .map(|(index, argument)| {
                        type_argument_serializer_plan(
                            ir,
                            ctx,
                            argument,
                            scope,
                            annotated.arg(index),
                        )
                    })
                    .collect::<Option<Vec<_>>>()?;
                return Some(ElementSerializerPlan::Generated {
                    classifier: fq_name,
                    arguments,
                });
            }
        }
    }
    // A DEPENDENCY's `@Serializable` class brings its own generated serializer: read that singleton
    // off the classpath, which is exactly what kotlinc emits
    // (`getstatic dep/Inner$$serializer.INSTANCE`). Deriving one here is impossible — the plugin only
    // generates serializers for what this file declares.
    // A provider-confirmed non-generic object is reachable through `INSTANCE`. A custom serializer
    // CLASS is never constructed here: kotlinc reaches it through the served classifier's
    // generated companion `serializer(…)`, which the external map records as `Companion`.
    match ctx.external_serializer(fq_name) {
        Some(&ExternalSerializer::Singleton(serializer)) if type_args.is_empty() => {
            return Some(ElementSerializerPlan::ExternalSingleton(serializer));
        }
        Some(ExternalSerializer::Object {
            serial_name,
            serial_info_unsupported,
        }) if type_args.is_empty() => {
            return Some(ElementSerializerPlan::Object {
                object: fq_name,
                serial_name: serial_name.clone(),
                serial_info_unsupported: *serial_info_unsupported,
            });
        }
        Some(ExternalSerializer::Companion {
            companion,
            type_parameters,
            base,
            ..
        }) => {
            if type_args.len() != *type_parameters {
                return None;
            }
            // The same rule a base this file declares follows, whichever file declares it.
            let arguments = (0..type_args.len())
                .map(|index| match base {
                    Some(base) => polymorphic_base_argument_plan(
                        ir,
                        ctx,
                        type_args,
                        index,
                        *base == PolymorphicBase::Sealed,
                        scope,
                        annotated,
                    ),
                    None => type_argument_serializer_plan(
                        ir,
                        ctx,
                        &type_args[index],
                        scope,
                        annotated.arg(index),
                    ),
                })
                .collect::<Option<Vec<_>>>()?;
            return Some(ElementSerializerPlan::ExternalCompanion {
                classifier: fq_name,
                companion: *companion,
                arguments,
            });
        }
        Some(ExternalSerializer::Polymorphic) => {
            return Some(ElementSerializerPlan::Polymorphic(fq_name));
        }
        Some(ExternalSerializer::PlainEnum {
            serial_name,
            declares_serial_name,
            entry_serial_names,
        }) if type_args.is_empty() => {
            return Some(ElementSerializerPlan::PlainEnum(
                super::enum_serializer::PlainEnumSerializer::external(
                    fq_name,
                    serial_name.clone(),
                    *declares_serial_name,
                    entry_serial_names.clone(),
                ),
            ));
        }
        _ => {}
    }
    if let Some(builtin) = builtin_element_serializer(ty) {
        // A builtin mapping is only usable when the ACTIVE runtime carries that class. The
        // long-standing primitive serializers always exist; the newer ones do not ship in every
        // supported kotlinx.serialization artifact, and emitting a reference to a class that is
        // absent would fail at class-load rather than here. Declining leaves the caller to bail
        // with a diagnostic, which is the same answer as any other underivable element.
        if builtin.requires_runtime_declaration && !ctx.runtime_provides(builtin.serializer) {
            return None;
        }
        return Some(ElementSerializerPlan::Builtin(builtin.serializer));
    }
    None
}

/// The serializer a sealed or abstract base's generated `serializer(…)` is handed for its type
/// parameter `index`. kotlinc hands an abstract class a `UnitSerializer` for each, since its
/// `PolymorphicSerializer` never reads them, and does the same for a sealed type's star projection,
/// which names no type to serialize.
fn polymorphic_base_argument_plan(
    ir: &IrFile,
    ctx: &PluginContext,
    type_args: &[Ty],
    index: usize,
    is_sealed: bool,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
) -> Option<ElementSerializerPlan> {
    let projected_star = type_args
        .get(index)
        .is_some_and(|argument| matches!(argument.kind(), TyKind::StarProjection(_)));
    if is_sealed && !projected_star {
        type_argument_serializer_plan(ir, ctx, type_args.get(index)?, scope, annotated.arg(index))
    } else {
        Some(ElementSerializerPlan::ExternalSingleton(
            crate::types::type_name("kotlinx/serialization/internal/UnitSerializer"),
        ))
    }
}

/// Select a serializer passed as one generic serializer factory's type argument. A nullable
/// argument needs its own `.nullable` wrapper; the nullable-element encode/decode methods apply to
/// the containing property and cannot provide this nested argument's null semantics.
fn type_argument_serializer_plan(
    ir: &IrFile,
    ctx: &PluginContext,
    argument: &Ty,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
) -> Option<ElementSerializerPlan> {
    let readable = readable_type_argument(argument)?;
    let plan = element_serializer_plan_in(ir, ctx, &readable, scope, annotated)?;
    Some(if is_nullable(&readable) {
        ElementSerializerPlan::Nullable(Box::new(plan), readable.non_null())
    } else {
        plan
    })
}

/// The serializer a type-use `@Serializable(with = S::class)` names for one type. kotlinc reads an
/// `object` through `INSTANCE` and constructs a class through the primary constructor selected by
/// checked FIR. A serializer this compilation does not declare is classified by the provider and
/// its selected external constructor identity is preserved through target realization.
fn declared_serializer_plan(
    ir: &IrFile,
    ctx: &PluginContext,
    serializer: TypeName,
    served: &Ty,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
) -> Option<ElementSerializerPlan> {
    let class = ir
        .classes
        .iter()
        .position(|class| class.fq_name_id() == serializer);
    if let Some(class) = class {
        if ir.classes[class].is_object {
            return Some(ElementSerializerPlan::LocalSingleton(class as ClassId));
        }
    } else if ctx.external_serializer_is_object(serializer) == Some(true) {
        return Some(ElementSerializerPlan::ExternalSingleton(serializer));
    }
    let type_args = served.non_null().type_args();
    let construction = ir
        .type_use_serializer_constructions
        .get(&(serializer, u32::try_from(type_args.len()).ok()?))?
        .clone();
    let arguments = construction
        .operands
        .iter()
        .map(|&ordinal| {
            let ordinal = usize::try_from(ordinal).ok()?;
            type_argument_serializer_plan(
                ir,
                ctx,
                type_args.get(ordinal)?,
                scope,
                annotated.arg(ordinal),
            )
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ElementSerializerPlan::Constructed {
        construction,
        arguments,
    })
}

/// The checked read type of one projected serializer argument. An `in` projection has no readable
/// value type, so it cannot supply a serializer operand.
fn readable_type_argument(argument: &Ty) -> Option<Ty> {
    match argument.kind() {
        TyKind::OutProjection(inner) | TyKind::StarProjection(inner) => Some(inner),
        TyKind::InProjection(_) => None,
        _ => Some(*argument),
    }
}

fn emit_constructed_standard_serializer(
    ir: &mut IrFile,
    serializer: TypeName,
    arguments: Vec<ElementSerializerPlan>,
) -> ExprId {
    let arguments: Vec<ExprId> = arguments
        .into_iter()
        .map(|argument| {
            let argument = emit_element_serializer(ir, argument);
            narrow_to_kserializer(ir, argument)
        })
        .collect();
    // Constructed directly, not obtained from the `BuiltinSerializersKt` factory that returns the
    // same value. kotlinc's plugin emits the runtime serializer construction itself.
    let runtime = super::runtime_bindings::SerializationRuntime::of(ir);
    super::runtime_bindings::SerializationRuntime::construct(
        ir,
        serializer,
        runtime.standard_constructor(serializer, arguments.len()),
        arguments,
    )
}

/// kotlinc passes every serializer operand of a serializer factory (a constructed standard
/// serializer, the `nullable` extension) as a `KSerializer`: the cast is a `checkcast` wherever the
/// operand's static type is a concrete serializer class (`StringSerializer.INSTANCE`) and vanishes
/// where it already is `KSerializer` (a type parameter's serializer, another factory's result).
fn narrow_to_kserializer(ir: &mut IrFile, serializer: ExprId) -> ExprId {
    ir.add_expr(IrExpr::type_op(
        IrTypeOp::Cast,
        serializer,
        class_ty(KSERIALIZER_FQ),
    ))
}

fn emit_element_serializer(ir: &mut IrFile, plan: ElementSerializerPlan) -> ExprId {
    match plan {
        ElementSerializerPlan::Generated {
            classifier,
            arguments,
        } => {
            let arity = arguments.len();
            let arguments = arguments
                .into_iter()
                .map(|argument| emit_element_serializer(ir, argument))
                .collect();
            serializer_of_name(
                ir,
                classifier,
                vec![kserializer_of(class_ty("kotlin/Any")); arity],
                kserializer_of(Ty::obj_name(classifier)),
                arguments,
            )
        }
        ElementSerializerPlan::ConstructedStandard {
            serializer,
            arguments,
        } => emit_constructed_standard_serializer(ir, serializer, arguments),
        ElementSerializerPlan::ReferenceArray {
            element,
            serializer,
        } => {
            let class = ir.add_expr(IrExpr::KClassLiteral {
                classifier: Some(element),
                value: None,
                type_argument: true,
            });
            ir.set_logical_type(class, Ty::obj_args("kotlin/reflect/KClass", &[element]));
            let serializer = emit_narrowed_argument(ir, *serializer);
            let class_name = type_name(super::runtime_bindings::REFERENCE_ARRAY_SERIALIZER);
            let runtime = super::runtime_bindings::SerializationRuntime::of(ir);
            super::runtime_bindings::SerializationRuntime::construct(
                ir,
                class_name,
                runtime.standard_constructor(class_name, 2),
                vec![class, serializer],
            )
        }
        ElementSerializerPlan::Nullable(inner, serialized) => {
            let inner = emit_element_serializer(ir, *inner);
            let inner = narrow_to_kserializer(ir, inner);
            wrap_nullable_serializer(ir, inner, serialized)
        }
        ElementSerializerPlan::ContextualProperty {
            classifier,
            fallback,
            arguments,
        } => {
            let fallback = match fallback {
                Some(fallback) => {
                    let fallback = emit_element_serializer(ir, *fallback);
                    narrow_to_kserializer(ir, fallback)
                }
                None => ir.add_expr(IrExpr::Const(crate::ir::IrConst::Null)),
            };
            let elements: Vec<ExprId> = arguments
                .into_iter()
                .map(|argument| emit_element_serializer(ir, argument))
                .collect();
            let arguments = ir.add_expr(IrExpr::Vararg {
                array_type: Ty::obj_args("kotlin/Array", &[class_ty(KSERIALIZER_FQ)]),
                spreads: vec![false; elements.len()],
                elements,
                spreads_read_when_filled: Default::default(),
            });
            build_contextual_property_serializer(ir, classifier, fallback, arguments)
        }
        ElementSerializerPlan::Polymorphic(classifier) => {
            // An element's serializer has no serial-info annotations to carry: kotlinc passes the
            // empty array through the two-argument constructor.
            let annotations =
                super::cached_serializer::serial_info_annotations(ir, classifier, false);
            super::cached_serializer::polymorphic_serializer(ir, classifier, annotations)
        }
        ElementSerializerPlan::Object {
            object,
            serial_name,
            serial_info_unsupported,
        } => {
            let name = ir.add_expr(IrExpr::Const(crate::ir::IrConst::String(serial_name)));
            super::cached_serializer::object_serializer(ir, object, name, serial_info_unsupported)
        }
        ElementSerializerPlan::TypeParameter(serializer) => serializer.read(ir),
        ElementSerializerPlan::LocalSingleton(class) => super::singleton_of_class(ir, class),
        ElementSerializerPlan::PlainEnum(plain) => {
            super::enum_serializer::emit_plain_enum_serializer(ir, plain)
        }
        ElementSerializerPlan::ExternalSingleton(serializer) => {
            super::external_singleton_of(ir, serializer)
        }
        ElementSerializerPlan::ExternalCompanion {
            classifier,
            companion,
            arguments,
        } => {
            let arguments = arguments
                .into_iter()
                .map(|argument| emit_narrowed_argument(ir, argument))
                .collect();
            super::call_external_companion_serializer(ir, classifier, companion, arguments)
                .expect("a companion is a classifier of its own")
        }
        ElementSerializerPlan::Constructed {
            construction,
            arguments,
        } => {
            let args = arguments
                .into_iter()
                .map(|argument| emit_narrowed_argument(ir, argument))
                .collect();
            super::declared_serializer::emit_selected_construction(ir, construction, args)
        }
        ElementSerializerPlan::Builtin(serializer) => super::singleton_of(ir, serializer),
    }
}

/// An argument serializer of a companion's `serializer(…)`: kotlinc narrows each operand to the
/// `KSerializer` the callee takes, including the one a `.nullable` wraps and a collection's own.
pub(super) fn emit_narrowed_argument(ir: &mut IrFile, plan: ElementSerializerPlan) -> ExprId {
    let serializer = emit_element_serializer(ir, plan);
    narrow_to_kserializer(ir, serializer)
}

/// Emit the serializer a child-cache factory returns from the already-selected semantic plan.
///
/// kotlinc narrows the resulting serializer to `KSerializer`, as it does each of its operands.
/// Keeping that representation detail here lets the emitter build the intended IR once; callers
/// never reopen a generic `IrExpr::New` and guess what semantic plan produced it.
pub(super) fn emit_cached_element_serializer(
    ir: &mut IrFile,
    plan: ElementSerializerPlan,
) -> ExprId {
    let serializer = emit_element_serializer(ir, plan);
    narrow_to_kserializer(ir, serializer)
}

/// The serializer a `@Contextual` property is coded with where kotlinc builds it in place: the
/// same `ContextualSerializer(<type>::class, fallback, typeArgumentsSerializers)` its
/// `childSerializers()` caches.
pub(super) fn contextual_property_serializer(
    ir: &mut IrFile,
    ctx: &PluginContext,
    ty: &Ty,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
) -> Option<ExprId> {
    let plan = contextual_property_plan_in(ir, ctx, ty, scope, annotated)?;
    Some(emit_element_serializer(ir, plan))
}

pub(super) fn element_serializer_expr(
    ir: &mut IrFile,
    ctx: &PluginContext,
    ty: &Ty,
) -> Option<ExprId> {
    element_serializer_expr_in(ir, ctx, ty, TypeParameterSerializers::NONE, Spelled::NONE)
}

/// The serializer a type-use `@Serializable(with = …)` names for `served`, or the residual that
/// declines the file when one of its operands has no serializer.
pub(super) fn declared_element_serializer(
    ir: &mut IrFile,
    ctx: &PluginContext,
    serializer: TypeName,
    served: Ty,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
) -> ExprId {
    match declared_serializer_plan(ir, ctx, serializer, &served, scope, annotated) {
        Some(plan) => emit_element_serializer(ir, plan),
        None => unsupported_element_serializer(ir, served),
    }
}

/// [`element_serializer_expr`] inside a generic `$serializer`, whose type-parameter serializers
/// `scope` names.
pub(super) fn element_serializer_expr_in(
    ir: &mut IrFile,
    ctx: &PluginContext,
    ty: &Ty,
    scope: TypeParameterSerializers<'_>,
    annotated: &Spelled,
) -> Option<ExprId> {
    let plan = element_serializer_plan_in(ir, ctx, ty, scope, annotated)?;
    Some(emit_element_serializer(ir, plan))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_object_serial_info_remains_an_exact_residual() {
        let object = type_name("fixtures/Singleton");
        let mut ir = IrFile::default();
        super::super::runtime_bindings::record_for_test(&mut ir);
        let expression = emit_element_serializer(
            &mut ir,
            ElementSerializerPlan::Object {
                object,
                serial_name: crate::kt_string::KtString::from("fixtures.Singleton"),
                serial_info_unsupported: true,
            },
        );

        assert_eq!(expression, 3);
        assert_eq!(ir.exprs.len(), 4);
        assert!(matches!(
            ir.expr(2),
            IrExpr::PluginPlaceholder {
                plugin: "serialization",
                kind: "object-serial-info-annotations",
                exprs,
                data,
                types,
            } if exprs.is_empty() && data.as_slice() == [object] && types.is_empty()
        ));
    }
}
