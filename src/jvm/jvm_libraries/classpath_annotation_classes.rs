//! The declaration shape of an annotation class read from the classpath: the elements a Java
//! `@interface` exposes as an application's parameters, the defaults its elements declare, and the
//! targets an application written without a use-site prefix may land on.

use crate::jvm::classreader::{ClassInfo, MethodSig};
use crate::libraries::{
    AnnotationElementDefault, AnnotationParameterPolicy, AnnotationPositionalPolicy, FunctionSet,
    ParamList, PropKind, PropertyInfo, PropertyProducer, Visibility,
};
use crate::types::{AnnotationTargets, AnnotationValue, Ty, TyKind, TypeName};

/// The defaults the elements of the annotation class `class` declare, as its language reads them.
/// A Kotlin class literal names a Kotlin class, and `java.lang.Integer::class` is `Int::class`, so
/// a wrapper class a Kotlin annotation's `AnnotationDefault` names is the Kotlin primitive. A Java
/// default keeps the wrapper, which `int.class` is not.
pub(super) fn annotation_element_defaults(
    class: &ClassInfo,
) -> Vec<(Box<str>, AnnotationElementDefault)> {
    let defaults = class.annotation_element_defaults.clone();
    if !class.meta.is_present() {
        return defaults;
    }
    defaults
        .into_iter()
        .map(|(name, default)| match default {
            AnnotationElementDefault::Evaluated(value) => (
                name,
                AnnotationElementDefault::Evaluated(kotlin_value(value)),
            ),
            AnnotationElementDefault::Unevaluated => (name, default),
        })
        .collect()
}

/// `value` with each class literal naming a primitive wrapper read as the Kotlin primitive.
fn kotlin_value(value: AnnotationValue) -> AnnotationValue {
    match value {
        AnnotationValue::Class(ty) => AnnotationValue::Class(
            ty.obj_internal()
                .filter(|_| ty.type_args().is_empty())
                .and_then(crate::jvm::jvm_class_map::wrapper_to_kotlin_prim_name)
                .and_then(|primitive| {
                    crate::types::builtin_semantic(crate::types::type_name(primitive))
                })
                .unwrap_or(ty),
        ),
        AnnotationValue::Array(values) => {
            AnnotationValue::Array(values.into_iter().map(kotlin_value).collect())
        }
        AnnotationValue::Annotation {
            internal,
            values,
            written,
        } => AnnotationValue::Annotation {
            internal,
            values: values
                .into_iter()
                .map(|(name, value)| (name, kotlin_value(value)))
                .collect(),
            written,
        },
        value => value,
    }
}

/// Normalize a constructor-less annotation declaration into the common application shape while
/// JVM descriptors and `AnnotationDefault` are still provider-owned facts. Core never reparses a
/// descriptor or asks whether this classifier came from Java.
pub(super) fn java_annotation_parameter_list(class: &ClassInfo) -> Option<ParamList> {
    let mut elements = class
        .methods
        .iter()
        .filter(|method| is_java_annotation_element(method))
        .map(|method| {
            java_annotation_element_type(method)
                .map(|ty| (method.name.clone(), ty, method.has_annotation_default))
        })
        .collect::<Option<Vec<_>>>()?;
    let value_index = elements.iter().position(|(name, _, _)| name == "value");
    let value_vararg = value_index.is_some_and(|index| elements[index].1.array_elem().is_some());
    if let Some(index) = value_index {
        let value = elements.remove(index);
        elements.insert(0, value);
    }
    let positional = match (value_index, value_vararg) {
        (_, true) => AnnotationPositionalPolicy::ValueVararg,
        (Some(_), false) => AnnotationPositionalPolicy::Value,
        (None, false) => AnnotationPositionalPolicy::NamedOnly,
    };
    Some(ParamList {
        visibility: Visibility::Public,
        names: elements.iter().map(|(name, _, _)| name.clone()).collect(),
        defaults: elements.iter().map(|(_, _, default)| *default).collect(),
        types: elements.iter().map(|(_, ty, _)| *ty).collect(),
        recv_fun: vec![false; elements.len()].into(),
        vararg: value_vararg.then_some(0),
        annotation: Some(AnnotationParameterPolicy {
            positional,
            materialize_omitted_vararg: false,
        }),
    })
}

/// The properties Kotlin reads off the elements named `name` of the Java `@interface` `class`
/// (`annotation.value`), each moved out of `functions`: Kotlin declares an element as a `val`, so
/// it is never also a function (`annotation.value()` is not a call kotlinc accepts). Each getter
/// is the element's own method, publishing the element's Kotlin type (`KClass` for a `Class`)
/// over its physical result. Any other classifier publishes none.
pub(super) fn java_annotation_element_properties(
    class: &ClassInfo,
    owner: TypeName,
    receiver: Ty,
    name: &str,
    functions: &mut FunctionSet,
) -> Vec<PropertyInfo> {
    if class.meta.is_present() || class.access & crate::jvm::classfile::ACC_ANNOTATION == 0 {
        return Vec::new();
    }
    let mut properties = Vec::new();
    for method in class.methods.iter() {
        if method.name != name || !is_java_annotation_element(method) {
            continue;
        }
        let Some(ty) = java_annotation_element_type(method) else {
            continue;
        };
        let Some(position) = functions.overloads.iter().position(|function| {
            function.callable.physical_name() == method.name
                && function.callable.descriptor == method.descriptor
        }) else {
            continue;
        };
        let function = functions.overloads.remove(position);
        let mut getter = function.callable;
        getter.physical_name = Some(method.name.clone());
        getter.name = crate::names::property_getter_name(name);
        getter.ret = ty;
        properties.push(PropertyInfo {
            stores_backing_field: false,
            return_value_status: None,
            name: name.to_owned(),
            kind: PropKind::Member,
            receiver: Some(receiver),
            associated_classifier: None,
            associated_access_owner: None,
            companion_associated: false,
            formals: Vec::new(),
            formal_bounds: Vec::new(),
            ty,
            context_count: 0,
            context_param_names: Vec::new(),
            context_parameter_identities: Vec::new(),
            getter,
            setter: None,
            setter_visibility: Visibility::Public,
            setter_parameter_name: None,
            is_const: false,
            implicit_integer_coercion: false,
            compile_time_constant: None,
            metadata_constant_read: false,
            deprecated_hidden: false,
            accessor_availability: Default::default(),
            is_final: true,
            visibility: Visibility::Public,
            owner,
            receiver_rank: 0,
            source_key: None,
            stable_declaration: None,
            source_visible: true,
            getter_declaration: None,
            setter_declaration: None,
            source_member: None,
            // A declared `val`, not a property derived from a bean accessor.
            producer: PropertyProducer::KotlinAccessor,
            read_stability: crate::libraries::PropertyReadStability::Unstable,
        });
    }
    properties
}

/// Whether `method` is an element of the Java `@interface` that declares it.
pub(super) fn is_java_annotation_element(method: &MethodSig) -> bool {
    method.is_public() && !method.is_static() && method.name != "<init>"
}

/// The Kotlin type of the Java annotation element `method`, or `None` when its descriptor cannot be
/// read or it takes parameters.
pub(super) fn java_annotation_element_type(method: &MethodSig) -> Option<Ty> {
    // Java exposes a class-valued annotation element as `Class<T>`, while Kotlin application syntax
    // supplies a `KClass<T>`. Keep the generic argument decoded from the method's authoritative
    // `Signature` attribute: dropping it would accept `String::class` for
    // `Class<? extends Runnable>`. The physical descriptor remains provider-owned and unchanged.
    let kotlin_class_element = |semantic: Ty| {
        let arguments = match semantic.non_null().kind() {
            TyKind::Obj(_, arguments) => arguments,
            _ => crate::types::TyList::EMPTY,
        };
        Ty::obj_args_name(
            crate::types::type_name("kotlin/reflect/KClass"),
            arguments.as_slice(),
        )
    };
    let (parameters, ret) = crate::jvm::names::parse_method_descriptor(&method.descriptor)?;
    if !parameters.is_empty() {
        return None;
    }
    let erased = super::declared_desc_to_ty(ret);
    let generic = method
        .signature
        .as_deref()
        .and_then(super::parse_method_gsig)
        .map(|signature| signature.ret);
    let ty = match erased.array_elem() {
        Some(erased_element) if erased_element.non_null() == Ty::obj("java/lang/Class") => {
            let element = generic.and_then(Ty::array_elem).unwrap_or(erased_element);
            Ty::array(kotlin_class_element(element))
        }
        None if erased.non_null() == Ty::obj("java/lang/Class") => {
            kotlin_class_element(generic.unwrap_or(erased))
        }
        Some(_) | None => erased,
    };
    (ty != Ty::Error).then_some(ty)
}

/// Where an application of this classpath annotation, written with no use-site prefix, may land.
///
/// A KOTLIN annotation carries `@kotlin.annotation.Target(allowedTargets = …)` — the only form that
/// can name `PROPERTY` — and declaring none means "applicable everywhere". A JAVA `@interface`
/// carries `@java.lang.annotation.Target(ElementType…)`, and Java has no property: kotlinc places a
/// bare Java annotation written on a Kotlin property on its parameter or backing field instead.
pub(super) fn classpath_annotation_targets(ci: &ClassInfo) -> AnnotationTargets {
    if !ci.kotlin_targets.is_empty() {
        return AnnotationTargets::kotlin(ci.kotlin_targets.iter().filter_map(|entry| {
            // The class reader kept only `kotlin.annotation.AnnotationTarget` elements.
            crate::types::KotlinTarget::of_entry(
                crate::types::type_name("kotlin/annotation/AnnotationTarget"),
                entry,
            )
        }));
    }
    // A Kotlin annotation is identified by its own `@Metadata`; without a declared `@Target` it is
    // applicable everywhere.
    if ci.meta.class_kind.is_some() {
        return AnnotationTargets::DEFAULT;
    }
    AnnotationTargets::java(&ci.java_targets)
}
