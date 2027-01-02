/* Kotlin/Native type reflection objects materialized by the compiler. */
#include "krusty_internal.h"

/* ---- typeOf --------------------------------------------------------------------------------- */

/* `typeOf<T>()`: a `kotlin.reflect.KType`. The generator knows the whole type at the site, so each
   distinct one is a STATIC object, laid out as below, and this side only reads it: one per program
   for a type every file names alike, which the linker folds to one copy, else one per file. Nothing
   here allocates one, and the collector never sees one: the object lives in no chunk, and neither
   do the descriptors, the static `KClass` and the argument objects it points at.

   A projection's variance is Kotlin/Native's own encoding (`KVarianceMapper`): -1 for a star, 0
   invariant, 1 `in`, 2 `out`. A star carries no type. */
typedef struct KTypeOfObject KTypeOfObject;

typedef struct KTypeOfArgument {
    kt_long variance;
    const KTypeOfObject *type;
} KTypeOfArgument;

struct KTypeOfObject {
    KObjectHeader header;
    /* The descriptor for a class classifier. A parameter names its declaration instead. */
    const KType *classifier;
    /* The static `KClass` or `KTypeParameter` exposed by the classifier property. */
    KRef classifier_object;
    kt_long nullable;
    kt_long argument_count;
    KTypeOfArgument arguments[];
};

/* One static parameter per declaration. Its bounds are the declared types, in source order. */
typedef struct KTypeParameterObject {
    KObjectHeader header;
    const char *name;
    kt_long name_length;
    kt_long variance;
    kt_long reified;
    kt_long bound_count;
    /* The declaring class's qualified name, or the declaring function's or property getter's full
       mangled name, as kotlinc-native writes it. Equality and hashing include it; NULL where the
       declaration's owner is not known, which leaves the parameter equal to itself alone. */
    const char *container;
    kt_long container_length;
    const KTypeOfObject *bounds[];
} KTypeParameterObject;

static kt_boolean kt_ktype_parameter_equals(KRef self, KRef other);
static kt_int kt_ktype_parameter_hash_code(KRef self);

static const kt_fn kt_ktype_parameter_vtable[] = {
    (kt_fn)kt_ktype_parameter_equals, (kt_fn)kt_ktype_parameter_hash_code,
    (kt_fn)kt_ktype_parameter_name};

static const KType *const kt_ktype_parameter_interfaces[] = {
    &kt_type_ktype_parameter, &kt_type_kclassifier};

const KType kt_type_ktype_parameter_impl = {
    KT_NAMED("kotlin.native.internal.", "KTypeParameterImpl"),
    .instance_size = sizeof(KTypeParameterObject),
    .super = &kt_type_any,
    .vtable = kt_ktype_parameter_vtable,
    .vtable_length = 3,
    .interfaces = kt_ktype_parameter_interfaces,
    .interface_count = 2,
};

KRef kt_ktype_parameter_name(KRef self) {
    if (self == NULL) {
        kt_null_receiver();
        return NULL;
    }
    const KTypeParameterObject *parameter = (const KTypeParameterObject *)self;
    return kt_string_utf8(parameter->name, (kt_int)parameter->name_length);
}

static kt_boolean kt_static_text_equal(const char *left, kt_long left_length, const char *right,
                                       kt_long right_length) {
    if (left_length != right_length) {
        return 0;
    }
    for (kt_long index = 0; index < left_length; index++) {
        if (left[index] != right[index]) {
            return 0;
        }
    }
    return 1;
}

/* `KTypeParameterImpl.equals`: the same name declared by the same container. */
static kt_boolean kt_ktype_parameter_equals(KRef self, KRef other) {
    if (self == other) {
        return 1;
    }
    if (self == NULL || other == NULL || other->header.type != &kt_type_ktype_parameter_impl) {
        return 0;
    }
    const KTypeParameterObject *left = (const KTypeParameterObject *)self;
    const KTypeParameterObject *right = (const KTypeParameterObject *)other;
    return left->container != NULL && right->container != NULL &&
           kt_static_text_equal(left->container, left->container_length, right->container,
                                right->container_length) &&
           kt_static_text_equal(left->name, left->name_length, right->name, right->name_length);
}

/* `KTypeParameterImpl.hashCode`: `container.hashCode() * 31 + name.hashCode()`. A parameter whose
   container is unknown hashes as the object it is. */
static kt_int kt_ktype_parameter_hash_code(KRef self) {
    const KTypeParameterObject *parameter = (const KTypeParameterObject *)self;
    if (parameter->container == NULL) {
        return kt_any_hash_code(self);
    }
    KRef container = kt_string_utf8(parameter->container, (kt_int)parameter->container_length);
    KRef name = kt_string_utf8(parameter->name, (kt_int)parameter->name_length);
    return (kt_int)((uint32_t)kt_hash_code(container) * 31u + (uint32_t)kt_hash_code(name));
}

KRef kt_ktype_parameter_upper_bounds(KRef self) {
    if (self == NULL) {
        kt_null_receiver();
        return NULL;
    }
    const KTypeParameterObject *parameter = (const KTypeParameterObject *)self;
    KRef elements = kt_array_new(&kt_type_array, (kt_int)parameter->bound_count);
    for (kt_long index = 0; index < parameter->bound_count; index++) {
        kt_elements_of(elements)[index] = (KRef)parameter->bounds[index];
    }
    return kt_list_of(elements);
}

kt_boolean kt_ktype_parameter_is_reified(KRef self) {
    if (self == NULL) {
        kt_null_receiver();
        return 0;
    }
    return ((const KTypeParameterObject *)self)->reified != 0;
}

#define KT_VARIANCE_STAR (-1)
#define KT_VARIANCE_IN 1
#define KT_VARIANCE_OUT 2

static kt_boolean kt_ktype_equals(KRef self, KRef other);
static kt_int kt_ktype_hash_code(KRef self);
static KRef kt_ktype_to_string(KRef self);

static const kt_fn kt_ktype_vtable[] = {(kt_fn)kt_ktype_equals, (kt_fn)kt_ktype_hash_code,
                                        (kt_fn)kt_ktype_to_string};

static const KType *const kt_ktype_interfaces[] = {&kt_type_ktype};

/* Kotlin/Native's own class for what `typeOf` answers, so a program printing `t::class` sees the
   name Kotlin/Native shows. */
const KType kt_type_ktype_impl = {KT_NAMED("kotlin.reflect.", "KTypeImpl"),
                                  .instance_size = sizeof(KTypeOfObject),
                                  .super = &kt_type_any,
                                  .vtable = kt_ktype_vtable,
                                  .vtable_length = 3,
                                  .interfaces = kt_ktype_interfaces,
                                  .interface_count = 1};

/* Kotlin/Native represents recursive parameter bounds by a separate KType implementation.
   Reading its type data raises an ordinary Kotlin exception. Merely making a reference to a
   generic callable need not run this code. */
static const kt_fn kt_recursive_ktype_vtable[] = {
    (kt_fn)kt_ktype_equals, (kt_fn)kt_ktype_hash_code, (kt_fn)kt_ktype_to_string};

static const KType kt_type_recursive_ktype = {
    KT_NAMED("kotlin.native.internal.", "KTypeImplForTypeParametersWithRecursiveBounds"),
    .instance_size = sizeof(KTypeOfObject),
    .super = &kt_type_any,
    .vtable = kt_recursive_ktype_vtable,
    .vtable_length = 3,
    .interfaces = kt_ktype_interfaces,
    .interface_count = 1,
};

const KTypeOfObject kt_recursive_ktype = {.header = {.type = &kt_type_recursive_ktype}};

static kt_boolean kt_recursive_ktype_read(const KTypeOfObject *type) {
    if (type->header.type != &kt_type_recursive_ktype) {
        return 0;
    }
    static const char message[] = "Type parameters with recursive bounds are not yet supported in reflection";
    kt_illegal_state(kt_string_utf8(message, (kt_int)(sizeof(message) - 1)));
    return 1;
}

/* The static object `self` is. The generator dispatches a program's own `KType` implementations
   to their overrides before calling here, so anything else is one it could not see, which this
   side refuses rather than read as an object it is not. */
static const KTypeOfObject *kt_ktype_of(KRef self) {
    if (kt_recursive_ktype_read((const KTypeOfObject *)self)) {
        return NULL;
    }
    if (self->header.type != &kt_type_ktype_impl) {
        KT_FAIL("krusty: a `KType` member of an implementation this program's runtime did not "
                "build\n");
    }
    return (const KTypeOfObject *)self;
}

KRef kt_ktype_classifier(KRef self) {
    if (self == NULL) {
        kt_null_receiver();
        return NULL;
    }
    const KTypeOfObject *type = kt_ktype_of(self);
    return type == NULL ? NULL : type->classifier_object;
}

/* The variance codes of the arguments of `self`, one `Int` each, as the stdlib's
   `KTypeProjectionList` reads them: -1 for a star projection, 0 invariant, 1 `in`, 2 `out`. */
KRef kt_ktype_argument_variances(KRef self) {
    if (self == NULL) {
        kt_null_receiver();
        return NULL;
    }
    const KTypeOfObject *type = kt_ktype_of(self);
    if (type == NULL) {
        return NULL;
    }
    KRef variances = kt_array_new(&kt_type_int_array, (kt_int)type->argument_count);
    for (kt_long index = 0; index < type->argument_count; index++) {
        ((kt_int *)kt_elements_of(variances))[index] = (kt_int)type->arguments[index].variance;
    }
    return variances;
}

/* The argument types of `self`, `null` for a star projection, in the order of its variances. */
KRef kt_ktype_argument_types(KRef self) {
    if (self == NULL) {
        kt_null_receiver();
        return NULL;
    }
    const KTypeOfObject *type = kt_ktype_of(self);
    if (type == NULL) {
        return NULL;
    }
    KRef types = kt_array_new(&kt_type_array, (kt_int)type->argument_count);
    for (kt_long index = 0; index < type->argument_count; index++) {
        kt_elements_of(types)[index] = (KRef)type->arguments[index].type;
    }
    return types;
}

kt_boolean kt_ktype_is_marked_nullable(KRef self) {
    if (self == NULL) {
        kt_null_receiver();
        return 0;
    }
    const KTypeOfObject *type = kt_ktype_of(self);
    return type != NULL && type->nullable != 0;
}

/* Structural, as `KTypeImpl.equals` is: the same classifier, the same nullability, and the same
   projections in order. A program-wide type is one object, so identity answers it at once; one
   naming a class only its file describes is that file's own object, compared field by field. */
static kt_boolean kt_ktype_same(const KTypeOfObject *left, const KTypeOfObject *right) {
    if (kt_recursive_ktype_read(left) || kt_recursive_ktype_read(right)) {
        return 0;
    }
    if (left == right) {
        return 1;
    }
    if (left->classifier != right->classifier ||
        (left->classifier == NULL &&
         !kt_ktype_parameter_equals(left->classifier_object, right->classifier_object)) ||
        left->nullable != right->nullable ||
        left->argument_count != right->argument_count) {
        return 0;
    }
    for (kt_long index = 0; index < left->argument_count; index++) {
        const KTypeOfArgument *a = &left->arguments[index];
        const KTypeOfArgument *b = &right->arguments[index];
        if (a->variance != b->variance) {
            return 0;
        }
        if (a->variance != KT_VARIANCE_STAR && !kt_ktype_same(a->type, b->type)) {
            return 0;
        }
    }
    return 1;
}

static kt_boolean kt_ktype_equals(KRef self, KRef other) {
    const KTypeOfObject *left = kt_ktype_of(self);
    if (left == NULL || other == NULL) {
        return 0;
    }
    if (other->header.type != &kt_type_ktype_impl &&
        other->header.type != &kt_type_recursive_ktype) {
        return 0;
    }
    return kt_ktype_same(left, (const KTypeOfObject *)other);
}

/* `KTypeImpl.hashCode`'s shape: `(classifier * 31 + arguments) * 31 + isMarkedNullable`, where the
   arguments hash as a list of `KTypeProjection`s do. The classifier's part is the class literal's
   own hash, so equal types hash equally across files. */
static kt_int kt_ktype_hash(const KTypeOfObject *type) {
    if (kt_recursive_ktype_read(type)) {
        return 0;
    }
    uintptr_t address = (uintptr_t)type->classifier;
    uint32_t classifier = type->classifier == NULL
                              ? (uint32_t)kt_ktype_parameter_hash_code(type->classifier_object)
                              : (uint32_t)((address >> 4) ^ (address >> 36));
    uint32_t arguments = 1;
    for (kt_long index = 0; index < type->argument_count; index++) {
        const KTypeOfArgument *argument = &type->arguments[index];
        uint32_t projection = 0;
        if (argument->variance != KT_VARIANCE_STAR) {
            projection = (uint32_t)(argument->variance + 1) * 31u +
                         (uint32_t)kt_ktype_hash(argument->type);
        }
        arguments = arguments * 31u + projection;
    }
    uint32_t nullable = type->nullable ? 1231u : 1237u;
    return (kt_int)((classifier * 31u + arguments) * 31u + nullable);
}

static kt_int kt_ktype_hash_code(KRef self) {
    const KTypeOfObject *type = kt_ktype_of(self);
    return type == NULL ? 0 : kt_ktype_hash(type);
}

#define KT_LITERAL(text) kt_string_utf8(text, (kt_int)(sizeof(text) - 1))

/* `KTypeImpl.toString`: the classifier's qualified name, or its simple name where it has none,
   then the projections, then `?`. A classifier with neither name prints `???` and nothing else. */
static KRef kt_ktype_render(const KTypeOfObject *type) {
    if (kt_recursive_ktype_read(type)) {
        return NULL;
    }
    const KType *classifier = type->classifier;
    KRef text;
    if (classifier == NULL) {
        text = kt_ktype_parameter_name(type->classifier_object);
    } else if (classifier->class_names == KT_CLASS_NAMES_MEMBER && classifier->qualified_name != NULL) {
        text = kt_string_utf8(classifier->qualified_name, (kt_int)classifier->qualified_name_length);
    } else if (classifier->simple_name != NULL) {
        text = kt_string_utf8(classifier->simple_name, (kt_int)classifier->simple_name_length);
    } else {
        return KT_LITERAL("???");
    }
    if (type->argument_count > 0) {
        text = kt_string_plus(text, KT_LITERAL("<"));
        for (kt_long index = 0; index < type->argument_count; index++) {
            const KTypeOfArgument *argument = &type->arguments[index];
            if (index > 0) {
                text = kt_string_plus(text, KT_LITERAL(", "));
            }
            if (argument->variance == KT_VARIANCE_STAR) {
                text = kt_string_plus(text, KT_LITERAL("*"));
                continue;
            }
            if (argument->variance == KT_VARIANCE_IN) {
                text = kt_string_plus(text, KT_LITERAL("in "));
            } else if (argument->variance == KT_VARIANCE_OUT) {
                text = kt_string_plus(text, KT_LITERAL("out "));
            }
            KRef rendered_argument = kt_ktype_render(argument->type);
            if (rendered_argument == NULL) {
                return NULL;
            }
            text = kt_string_plus(text, rendered_argument);
        }
        text = kt_string_plus(text, KT_LITERAL(">"));
    }
    if (type->nullable) {
        text = kt_string_plus(text, KT_LITERAL("?"));
    }
    return text;
}

#undef KT_LITERAL

static KRef kt_ktype_to_string(KRef self) {
    const KTypeOfObject *type = kt_ktype_of(self);
    return type == NULL ? NULL : kt_ktype_render(type);
}
