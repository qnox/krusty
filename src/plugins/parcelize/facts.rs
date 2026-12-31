//! What the Parcelize transform needs from a file, recorded at the frontend/backend handoff: the
//! parcelized classes, the serializer of each of their properties, and the `Parcel` members the
//! serializers call. Every class the port does not cover yet is rejected here.

use crate::ir::{ClassId, ExprId, FunId, IrExpr, IrFile};
use crate::plugins::runtime_declarations::PluginRuntime;
use crate::plugins::{PluginRejection, PluginSourceView};
use crate::types::{ClassifierDeclarationKind, Ty, TypeName};

use super::frontend::{declaration, DESCRIBE_CONTENTS, WRITE_TO_PARCEL};
use super::serializers::{ClassifierShape, ParcelRuntime, ParcelSerializer, ParcelValue};

/// The Parcelize facts of one file.
pub struct ParcelizeFileFacts {
    /// The file, which roots the local `Creator` classes' naming provenance.
    pub(super) source: crate::ir::IrModuleSource,
    pub(super) runtime: ParcelRuntime,
    pub(super) classes: Vec<ParcelizedClass>,
}

/// A class the transform completes.
pub(super) struct ParcelizedClass {
    pub(super) class: ClassId,
    /// An `object`, which has no properties to parcel: it is written as the `Int` 1 and read back
    /// as its single instance.
    pub(super) is_object: bool,
    /// An `enum class`, which is written as its constant's name and read back through `valueOf`.
    pub(super) is_enum: bool,
    pub(super) describe_contents: FunId,
    pub(super) write_to_parcel: FunId,
    /// The primary-constructor properties, in parameter order.
    pub(super) properties: Vec<ParcelableProperty>,
}

/// One primary-constructor property kotlinc's `parcelableProperties` lists.
pub(super) struct ParcelableProperty {
    /// The backing field's index in the class.
    pub(super) field: u32,
    pub(super) ty: Ty,
    pub(super) serializer: ParcelSerializer,
}

const PARCELABLE: &str = "android/os/Parcelable";
/// The `Parcelable` classes kotlinc parcels through a serializer of their own: bundles and
/// sparse boolean arrays.
const BUNDLES: [&str; 3] = [
    "android/os/Bundle",
    "android/os/PersistableBundle",
    "android/util/SparseBooleanArray",
];
const IBINDER: &str = "android/os/IBinder";
const SERIALIZABLE: &str = "java/io/Serializable";
/// The classifiers `IrParcelSerializerFactory` matches by name before it reaches the `Serializable`
/// supertype check: the boxed primitives and strings, collections, maps, sparse arrays, ranges,
/// `Duration`, `Uuid`, sizes and file descriptors, each of which is `Serializable` on the JVM.
const DEDICATED_SERIALIZERS: &[&str] = &[
    "java/lang/String",
    "java/lang/CharSequence",
    "java/lang/Byte",
    "java/lang/Boolean",
    "java/lang/Character",
    "java/lang/Short",
    "java/lang/Integer",
    "java/lang/Long",
    "java/lang/Float",
    "java/lang/Double",
    "java/io/FileDescriptor",
    "android/util/Size",
    "android/util/SizeF",
    "android/util/SparseIntArray",
    "android/util/SparseLongArray",
    "android/util/SparseArray",
    "kotlin/time/Duration",
    "kotlin/uuid/Uuid",
    "kotlin/ranges/IntRange",
    "kotlin/ranges/CharRange",
    "kotlin/ranges/LongRange",
    "java/util/List",
    "java/util/ArrayList",
    "java/util/ArrayDeque",
    "java/util/Set",
    "java/util/HashSet",
    "java/util/LinkedHashSet",
    "java/util/NavigableSet",
    "java/util/SortedSet",
    "java/util/Map",
    "java/util/HashMap",
    "java/util/LinkedHashMap",
    "java/util/SortedMap",
    "java/util/NavigableMap",
    "java/util/TreeMap",
    "java/util/concurrent/ConcurrentHashMap",
    "kotlin/collections/List",
    "kotlin/collections/MutableList",
    "kotlin/collections/ArrayList",
    "kotlin/collections/ArrayDeque",
    "kotlin/collections/Set",
    "kotlin/collections/MutableSet",
    "kotlin/collections/HashSet",
    "kotlin/collections/LinkedHashSet",
    "kotlin/collections/Map",
    "kotlin/collections/MutableMap",
    "kotlin/collections/HashMap",
    "kotlin/collections/LinkedHashMap",
    "kotlinx/collections/immutable/PersistentList",
    "kotlinx/collections/immutable/ImmutableList",
    "kotlinx/collections/immutable/PersistentSet",
    "kotlinx/collections/immutable/ImmutableSet",
    "kotlinx/collections/immutable/PersistentMap",
    "kotlinx/collections/immutable/ImmutableMap",
];
const PARCELER: &str = "kotlinx/parcelize/Parceler";

/// The plugin-owned body a generated member holds until [`super::generate`] completes it.
pub(super) const GENERATED_BODY: &str = "generated-body";

/// Record the parcelized classes of `ir`, or reject what the port does not cover.
pub(super) fn record(
    ir: &mut IrFile,
    annotations: &[TypeName],
    source: &PluginSourceView<'_>,
    runtime: &mut dyn PluginRuntime,
    rejections: &mut Vec<PluginRejection>,
) {
    let mut classes = Vec::new();
    let parcelized_here = ir
        .classes
        .iter()
        .filter(|class| {
            class
                .applied_annotations
                .applications()
                .any(|annotation| annotations.contains(&annotation.internal))
        })
        .map(|class| class.fq_name_id())
        .collect::<Vec<_>>();
    let shape = |classifier: TypeName| match runtime.classifier(classifier) {
        // kotlinc asks for a Parcelable subclass before an enum, so a final parcelized enum of
        // this module takes the serializer of its own `writeToParcel` and `CREATOR`.
        Some(fact) if fact.in_module && fact.is_final && parcelized_here.contains(&classifier) => {
            ClassifierShape::FileParcelize
        }
        // kotlinc parcels a final class of the module through its own `writeToParcel` and `CREATOR`
        // when it is `@Parcelize` or declares a `CREATOR` field.
        Some(fact)
            if fact.in_module
                && fact.is_final
                && fact
                    .annotations
                    .iter()
                    .any(|annotation| annotations.contains(&annotation.annotation)) =>
        {
            ClassifierShape::Declared
        }
        Some(fact)
            if fact.in_module
                && fact.is_final
                && fact.creator_field_type.is_some()
                && inherits(&*runtime, classifier, PARCELABLE) =>
        {
            // A `CREATOR` the generated reader cannot call as a `Parcelable.Creator` is not covered.
            if fact.creator_field_type == Some(super::creator_interface()) {
                ClassifierShape::Declared
            } else {
                ClassifierShape::Other
            }
        }
        // A Parcelable value class not covered above is boxed to be parcelled, which is its own
        // serializer.
        Some(fact) if fact.value_class.is_some() && inherits(&*runtime, classifier, PARCELABLE) => {
            ClassifierShape::Other
        }
        // kotlinc has dedicated bundle and sparse-array serializers ahead of the generic Parcelable one.
        _ if BUNDLES.iter().any(|bundle| classifier.matches(bundle)) => ClassifierShape::Other,
        _ if inherits(&*runtime, classifier, PARCELABLE) => ClassifierShape::Parcelable,
        // An enum that is not Parcelable is written by its name.
        Some(fact) if fact.kind == ClassifierDeclarationKind::Enum => ClassifierShape::Enum,
        // The classifiers kotlinc's factory gives a serializer of their own ahead of the
        // `Serializable` one, which this port does not implement yet.
        _ if DEDICATED_SERIALIZERS
            .iter()
            .any(|dedicated| classifier.matches(dedicated)) =>
        {
            ClassifierShape::Other
        }
        Some(fact) if fact.kind == ClassifierDeclarationKind::Object => ClassifierShape::Other,
        _ if inherits(&*runtime, classifier, IBINDER) => ClassifierShape::Other,
        _ if inherits(&*runtime, classifier, SERIALIZABLE) => ClassifierShape::Serializable,
        _ => ClassifierShape::Other,
    };
    let inherited = |classifier: TypeName, target: &str| inherits(runtime, classifier, target);
    for (index, class) in ir.classes.iter().enumerate() {
        let parcelized = class
            .applied_annotations
            .applications()
            .any(|annotation| annotations.contains(&annotation.internal));
        if !parcelized {
            continue;
        }
        match parcelized_class(ir, index as ClassId, &shape, &inherited) {
            Ok(class) => classes.push(class),
            Err(what) => rejections.push(rejection(source, class, what)),
        }
    }
    if classes.is_empty() || !rejections.is_empty() {
        return;
    }
    let mut used = classes
        .iter()
        .flat_map(|class| &class.properties)
        .map(|property| property.serializer.value)
        .collect::<Vec<_>>();
    if classes.iter().any(|class| class.is_object) {
        // An object is written and read as an `Int` marker.
        used.push(ParcelValue::Int);
    }
    for class in classes.iter().filter(|class| class.is_enum) {
        // An enum is written and read as its name.
        used.push(ParcelValue::Enum(
            ir.classes[class.class as usize].fq_name_id(),
        ));
    }
    let runtime = match ParcelRuntime::bind(runtime, &used) {
        Ok(runtime) => runtime,
        Err(missing) => {
            let class = &ir.classes[classes[0].class as usize];
            rejections.push(PluginRejection {
                refusal: true,
                span: rejection(source, class, "").span,
                message: format!("krusty's Parcelize compiler plugin cannot run: {missing}"),
            });
            return;
        }
    };
    // Each generated member is implemented from here on, for every declaration record; its body
    // is realized with the rest of the transform.
    for class in &classes {
        for function in [class.describe_contents, class.write_to_parcel] {
            let placeholder = generated_body_placeholder(ir);
            assert!(
                ir.functions[function as usize]
                    .body
                    .replace(placeholder)
                    .is_none(),
                "a frontend-declared Parcelize member has no body of its own"
            );
        }
    }
    let mut top_level = ir.classes[classes[0].class as usize].fq_name_id();
    while let Some(owner) = top_level.nested_owner() {
        top_level = owner;
    }
    let source = crate::ir::IrModuleSource {
        source: source.source,
        package: top_level.namespace(),
    };
    ir.parcelize = Some(Box::new(ParcelizeFileFacts {
        source,
        runtime,
        classes,
    }));
}

fn generated_body_placeholder(ir: &mut IrFile) -> ExprId {
    ir.add_expr(IrExpr::PluginPlaceholder {
        plugin: "parcelize",
        kind: GENERATED_BODY,
        exprs: Vec::new(),
        data: Vec::new(),
        types: Vec::new(),
    })
}

/// Whether `classifier` is, or inherits, `target`, through the supertypes the runtime reports.
fn inherits(runtime: &dyn PluginRuntime, classifier: TypeName, target: &str) -> bool {
    let mut pending = vec![classifier];
    let mut seen = Vec::new();
    while let Some(next) = pending.pop() {
        if next.matches(target) {
            return true;
        }
        if seen.contains(&next) {
            continue;
        }
        seen.push(next);
        if let Some(fact) = runtime.classifier(next) {
            pending.extend(fact.supertypes);
        }
    }
    false
}

/// The facts of a parcelized class, or the construct the port does not cover yet.
fn parcelized_class(
    ir: &IrFile,
    index: ClassId,
    shape: &dyn Fn(TypeName) -> ClassifierShape,
    inherited: &dyn Fn(TypeName, &str) -> bool,
) -> Result<ParcelizedClass, &'static str> {
    let class = &ir.classes[index as usize];
    if class.is_interface || class.is_annotation || class.is_value {
        return Err("a parcelized interface, annotation or value class");
    }
    if class.is_abstract || class.is_sealed || class.is_open {
        return Err("a parcelized class that is not final");
    }
    if class.is_inner_class || class.is_local_class {
        return Err("a parcelized inner or local class");
    }
    if !class.is_enum && !class.superclass.matches("kotlin/Any") {
        return Err("a parcelized class with a superclass");
    }
    let has_parceler_companion = class
        .companion_class
        .is_some_and(|companion| inherited(companion, PARCELER));
    if has_parceler_companion {
        return Err("a parcelized class whose companion object is a custom Parceler");
    }
    if !class
        .interfaces
        .iter()
        .any(|interface| inherited(interface, PARCELABLE))
    {
        return Err("a parcelized class that is not Parcelable");
    }
    if !class.type_params.is_empty() {
        return Err("a generic parcelized class");
    }
    let owner = class.fq_name_id();
    let generated = |operation| {
        ir.plugin_declarations
            .functions
            .get(&declaration(operation))
            .into_iter()
            .flatten()
            .copied()
            .find(|&function| ir.functions[function as usize].dispatch_receiver == Some(owner))
    };
    let (Some(describe_contents), Some(write_to_parcel)) =
        (generated(DESCRIBE_CONTENTS), generated(WRITE_TO_PARCEL))
    else {
        return Err("a parcelized class that declares describeContents or writeToParcel");
    };
    // An object or an enum has no primary-constructor properties to parcel: an enum's own
    // constructor parameters are its entries' arguments, not state.
    let stateless = class.is_object || class.is_enum;
    if class.ctor_args.is_empty() && !stateless {
        return Err("a parcelized class without primary-constructor properties");
    }
    let mut properties = Vec::with_capacity(class.ctor_args.len());
    for parameter in class.ctor_args.iter().filter(|_| !class.is_enum) {
        let (true, Some(name), Some(field)) =
            (parameter.is_field, &parameter.name, parameter.field_index)
        else {
            return Err("a primary-constructor parameter that is not a property");
        };
        let property = class
            .properties
            .iter()
            .find(|property| property.name == *name)
            .expect("a primary-constructor property is one of the class's properties");
        if property
            .annotations
            .iter()
            .any(|annotation| super::is_runtime_annotation(*annotation))
        {
            return Err("a property with a Parcelize annotation");
        }
        let Some((value, null_aware)) = ParcelValue::of(parameter.ty, shape) else {
            return Err("a property of this type");
        };
        properties.push(ParcelableProperty {
            field,
            ty: parameter.ty,
            serializer: ParcelSerializer { value, null_aware },
        });
    }
    let stored_in_body = !class.is_enum
        && class.properties.iter().any(|property| {
            property.backing_field.is_some()
                && !class
                    .ctor_args
                    .iter()
                    .any(|parameter| parameter.name.as_deref() == Some(property.name.as_str()))
        });
    if stored_in_body {
        return Err("a parcelized class with a property declared in its body");
    }
    Ok(ParcelizedClass {
        class: index,
        is_object: class.is_object,
        is_enum: class.is_enum,
        describe_contents,
        write_to_parcel,
        properties,
    })
}

fn rejection(
    source: &PluginSourceView<'_>,
    class: &crate::ir::IrClass,
    what: &str,
) -> PluginRejection {
    let start = crate::plugins::line_start(source.text, class.decl_line);
    PluginRejection {
        refusal: true,
        span: crate::diag::Span::new(start, start),
        message: format!(
            "krusty's Parcelize compiler plugin does not support {what} yet; compile this module \
             with kotlinc"
        ),
    }
}
