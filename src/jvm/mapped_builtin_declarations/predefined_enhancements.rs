//! kotlinc's predefined nullability enhancement of JDK methods
//! (`PREDEFINED_FUNCTION_ENHANCEMENT_INFO_BY_SIGNATURE`).
//!
//! The JDK declares no nullability annotations, so kotlinc enhances these signatures from a table
//! of its own: each position of a method keeps its declared type (`not-platform`), is nullable
//! (`Map.putIfAbsent` returns `V?`), or is definitely non-null (`Map.merge` takes `V & Any`), and
//! a position the table leaves out stays flexible. The enhancement belongs to the declaration, so
//! it applies to the declared signature before a face's type arguments are substituted: `merge` of
//! a `Map<String, S?>` takes an `S` and returns an `S?`. The checked-in table names each method by
//! its exact physical owner, name and descriptor. A read-only collection face selects the members
//! it realizes as stubs from `mutable_methods_2_4.tsv` and reads the same rows; the classpath
//! applies every listed row to the JDK method it names.

use crate::types::{type_name, Ty, TyKind, TypeName};

const PREDEFINED_ENHANCEMENTS_2_4: &str = include_str!("predefined_enhancements_2_4.tsv");

/// kotlinc's `JavaTypeQualifiers` of one type component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Qualifier {
    /// `NULLABLE`: always `T?`.
    Nullable,
    /// `NOT_PLATFORM`: the declared type, with the nullability its substitution gives it.
    NotPlatform,
    /// `NOT_NULLABLE`: always `T & Any`.
    DefinitelyNotNull,
}

/// The qualifiers of one position, one per component of its declared type in kotlinc's pre-order
/// (the type itself, then each type argument's components); `None` leaves a component flexible.
type PositionQualifiers = Box<[Option<Qualifier>]>;

#[derive(Debug)]
struct PredefinedEnhancement {
    jvm_owner: TypeName,
    physical_name: &'static str,
    descriptor: &'static str,
    result: PositionQualifiers,
    parameters: Box<[PositionQualifiers]>,
}

fn position_qualifiers(field: &str, row: usize) -> PositionQualifiers {
    if field == "-" {
        return Box::new([]);
    }
    field
        .split(',')
        .map(|qualifier| match qualifier {
            "nullable" => Some(Qualifier::Nullable),
            "not-platform" => Some(Qualifier::NotPlatform),
            "not-null" => Some(Qualifier::DefinitelyNotNull),
            "-" => None,
            other => panic!("invalid predefined enhancement qualifier `{other}` in row {row}"),
        })
        .collect()
}

fn predefined_enhancements() -> &'static [PredefinedEnhancement] {
    static ENHANCEMENTS: std::sync::OnceLock<Box<[PredefinedEnhancement]>> =
        std::sync::OnceLock::new();
    ENHANCEMENTS.get_or_init(|| {
        PREDEFINED_ENHANCEMENTS_2_4
            .lines()
            .enumerate()
            .filter_map(|(index, line)| {
                if line.trim().is_empty() || line.starts_with('#') {
                    return None;
                }
                let row = index + 1;
                let mut fields = line.split('\t');
                let (Some(jvm_owner), Some(physical_name), Some(descriptor), Some(result)) =
                    (fields.next(), fields.next(), fields.next(), fields.next())
                else {
                    panic!("invalid predefined enhancement row {row}");
                };
                Some(PredefinedEnhancement {
                    jvm_owner: type_name(jvm_owner),
                    physical_name,
                    descriptor,
                    result: position_qualifiers(result, row),
                    parameters: fields
                        .map(|parameter| position_qualifiers(parameter, row))
                        .collect(),
                })
            })
            .collect::<Vec<_>>()
            .into_boxed_slice()
    })
}

/// The declared parameters and result of the JDK method `physical_name` `descriptor` that
/// `jvm_owner` declares, enhanced as kotlinc's predefined table enhances them. Each enhanced type
/// is still declared: substituting a type argument into it keeps the position's nullability
/// (`V?` stays nullable, `V & Any` drops the argument's `?`, and a flexible `V!` reads the
/// argument as a platform type).
pub fn enhance_jdk_signature(
    jvm_owner: TypeName,
    physical_name: &str,
    descriptor: &str,
    parameters: &[Ty],
    result: Ty,
) -> (Vec<Ty>, Ty) {
    let enhancement = listed_enhancement(jvm_owner, physical_name, descriptor);
    apply_enhancement(enhancement, parameters, result)
}

/// The listed row for this classpath JDK method, applied to the signature the class file
/// declares. A method the table does not name stays on the ordinary Java nullability path.
pub fn enhance_classpath_jdk_signature(
    jvm_owner: TypeName,
    physical_name: &str,
    descriptor: &str,
    parameters: &[Ty],
    result: Ty,
) -> Option<(Vec<Ty>, Ty)> {
    let enhancement = listed_enhancement(jvm_owner, physical_name, descriptor)?;
    Some(apply_enhancement(Some(enhancement), parameters, result))
}

/// The class whose row enhances the Java method `physical_name` `descriptor` declared by `class`:
/// `class` itself when the table lists it, otherwise the listed owner `class` inherits from. kotlinc
/// enhances a Java override with the row of the declaration it overrides, so
/// `ConcurrentHashMap.computeIfAbsent` reads `Map.computeIfAbsent`'s row. `inherits(class, owner)`
/// answers whether `class` is `owner` or one of its subtypes.
pub fn enhancement_owner(
    class: TypeName,
    physical_name: &str,
    descriptor: &str,
    inherits: impl Fn(TypeName, TypeName) -> bool,
) -> TypeName {
    if listed_enhancement(class, physical_name, descriptor).is_some() {
        return class;
    }
    predefined_enhancements()
        .iter()
        .find(|row| {
            row.physical_name == physical_name
                && row.descriptor == descriptor
                && inherits(class, row.jvm_owner)
        })
        .map_or(class, |row| row.jvm_owner)
}

/// Whether the classpath JDK method's result is enhanced to a not-null type. Java never checked
/// that result, so a use whose declared type rejects null is guarded. A nullable result admits
/// null, and a primitive result has no nullability.
pub fn classpath_jdk_result_is_not_null(
    jvm_owner: TypeName,
    physical_name: &str,
    descriptor: &str,
) -> bool {
    listed_enhancement(jvm_owner, physical_name, descriptor).is_some_and(|enhancement| {
        matches!(
            enhancement.result.first(),
            Some(Some(Qualifier::NotPlatform | Qualifier::DefinitelyNotNull))
        )
    })
}

/// Whether parameter `index` of a classpath JDK method is enhanced to a not-null type. A flexible
/// or nullable parameter still accepts null; `not-platform` and `not-null` do not.
pub fn classpath_jdk_parameter_rejects_null(
    jvm_owner: TypeName,
    physical_name: &str,
    descriptor: &str,
    index: usize,
) -> bool {
    listed_enhancement(jvm_owner, physical_name, descriptor).is_some_and(|enhancement| {
        matches!(
            enhancement
                .parameters
                .get(index)
                .and_then(|qualifiers| qualifiers.first().copied().flatten()),
            Some(Qualifier::NotPlatform | Qualifier::DefinitelyNotNull)
        )
    })
}

fn listed_enhancement(
    jvm_owner: TypeName,
    physical_name: &str,
    descriptor: &str,
) -> Option<&'static PredefinedEnhancement> {
    predefined_enhancements().iter().find(|enhancement| {
        enhancement.jvm_owner == jvm_owner
            && enhancement.physical_name == physical_name
            && enhancement.descriptor == descriptor
    })
}

fn apply_enhancement(
    enhancement: Option<&PredefinedEnhancement>,
    parameters: &[Ty],
    result: Ty,
) -> (Vec<Ty>, Ty) {
    fn qualifiers(position: Option<&PositionQualifiers>) -> &[Option<Qualifier>] {
        position.map_or(&[], |qualifiers| qualifiers)
    }
    let parameters = parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            let position = enhancement.and_then(|enhancement| enhancement.parameters.get(index));
            enhance_component(*parameter, qualifiers(position), &mut 0, true)
        })
        .collect();
    let result = enhance(
        result,
        qualifiers(enhancement.map(|enhancement| &enhancement.result)),
        &mut 0,
    );
    (parameters, result)
}

/// Enhance the type component at `next` and, before it is qualified, each of its type arguments.
fn enhance(ty: Ty, qualifiers: &[Option<Qualifier>], next: &mut usize) -> Ty {
    enhance_component(ty, qualifiers, next, false)
}

/// [`enhance`], where `consumed` marks a component a callee receives (a function type's parameter,
/// written `in T`): its type variable stays flexible only when the table leaves the component so.
fn enhance_component(
    ty: Ty,
    qualifiers: &[Option<Qualifier>],
    next: &mut usize,
    consumed: bool,
) -> Ty {
    let qualifier = qualifiers.get(*next).copied().flatten();
    *next += 1;
    let ty = match ty.kind() {
        TyKind::Obj(classifier, arguments) if !arguments.is_empty() => Ty::obj_args_name(
            classifier,
            &arguments
                .iter()
                .map(|argument| enhance_argument(*argument, qualifiers, next))
                .collect::<Vec<_>>(),
        ),
        _ => ty,
    };
    // A primitive or `Unit` position has no nullability to enhance.
    if ty.is_jvm_scalar() || ty == Ty::Unit {
        return ty;
    }
    match qualifier {
        Some(Qualifier::Nullable) => Ty::nullable(ty),
        // A consumed type variable the table leaves not-platform keeps its identity but not Java's
        // flexible bound: substituting a Kotlin argument for it yields that argument, not
        // `Argument!`, so a lambda written for the function type guards its parameter. A produced
        // one keeps the flexible bound, which keeps a generic result boxed.
        Some(Qualifier::NotPlatform) => match ty.kind() {
            TyKind::TyParam(name, bound)
                if consumed && matches!(bound.kind(), TyKind::PlatformNullable(_)) =>
            {
                Ty::ty_param(name.as_str(), Ty::nullable(bound.non_null()))
            }
            _ => ty,
        },
        Some(Qualifier::DefinitelyNotNull) => match ty.kind() {
            // Substitution reads a definitely non-null occurrence as its argument's non-null form.
            TyKind::TyParam(..) => Ty::from(TyKind::DefinitelyNotNull(ty)),
            _ => ty.definitely_non_null(),
        },
        None => Ty::platform_nullable(ty),
    }
}

/// A type argument occupies one component: a projection's qualifier applies to its bound, and a
/// star projection has no type to enhance.
fn enhance_argument(argument: Ty, qualifiers: &[Option<Qualifier>], next: &mut usize) -> Ty {
    match argument.kind() {
        TyKind::InProjection(bound) => {
            Ty::in_projection(enhance_component(bound, qualifiers, next, true))
        }
        TyKind::OutProjection(bound) => Ty::out_projection(enhance(bound, qualifiers, next)),
        TyKind::StarProjection(_) => {
            *next += 1;
            argument
        }
        _ => enhance(argument, qualifiers, next),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        classpath_jdk_parameter_rejects_null, classpath_jdk_result_is_not_null,
        enhance_classpath_jdk_signature, enhance_jdk_signature,
    };
    use crate::types::{ty_subst_applied_arguments, type_name, Ty, TyKind};

    fn formal(name: &str) -> Ty {
        Ty::ty_param(name, Ty::obj("kotlin/Any"))
    }

    fn bi_function(arguments: [Ty; 3]) -> Ty {
        Ty::obj_args(
            "java/util/function/BiFunction",
            &[
                Ty::in_projection(arguments[0]),
                Ty::in_projection(arguments[1]),
                Ty::out_projection(arguments[2]),
            ],
        )
    }

    /// `merge` of a `Map<String, S?>`: the value is `S`, the result `S?`, and the remapping
    /// function's arguments and result follow their own qualifiers.
    #[test]
    fn merge_keeps_its_declared_positions_distinct() {
        let (k, v) = (formal("K"), formal("V"));
        let (parameters, result) = enhance_jdk_signature(
            type_name("java/util/Map"),
            "merge",
            "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;",
            &[k, v, bi_function([v, v, v])],
            v,
        );
        let s = Ty::obj("stubs/S");
        let bindings: crate::fx_hash::HashMap<String, Ty> = [
            ("K".to_string(), Ty::obj("kotlin/String")),
            ("V".to_string(), Ty::nullable(s)),
        ]
        .into_iter()
        .collect();
        let applied: Vec<Ty> = parameters
            .iter()
            .map(|parameter| ty_subst_applied_arguments(*parameter, &bindings))
            .collect();
        assert_eq!(
            applied,
            [
                Ty::obj("kotlin/String"),
                s,
                bi_function([s, s, Ty::nullable(s)]),
            ]
        );
        assert_eq!(
            ty_subst_applied_arguments(result, &bindings),
            Ty::nullable(s)
        );
    }

    /// `putIfAbsent` keeps its declared key and value and returns `V?`.
    #[test]
    fn put_if_absent_keeps_its_declared_key() {
        let (k, v) = (formal("K"), formal("V"));
        let (parameters, result) = enhance_jdk_signature(
            type_name("java/util/Map"),
            "putIfAbsent",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[k, v],
            v,
        );
        assert_eq!(parameters, [k, v]);
        assert_eq!(result, Ty::nullable(v));
    }

    /// A method without an entry (`List.sort`), or another owner's method of the same name and
    /// descriptor (`ArrayList.removeFirst`), stays flexible. `LinkedList.removeFirst` is listed,
    /// so its result keeps the declared type parameter.
    #[test]
    fn an_unlisted_method_stays_flexible() {
        let e = formal("E");
        let comparator = Ty::obj_args("java/util/Comparator", &[Ty::in_projection(e)]);
        let flexible = Ty::platform_nullable(Ty::obj_args(
            "java/util/Comparator",
            &[Ty::in_projection(Ty::platform_nullable(e))],
        ));
        assert_eq!(
            enhance_jdk_signature(
                type_name("java/util/List"),
                "sort",
                "(Ljava/util/Comparator;)V",
                &[comparator],
                Ty::Unit,
            ),
            (vec![flexible], Ty::Unit)
        );
        assert_eq!(
            enhance_jdk_signature(
                type_name("java/util/LinkedList"),
                "removeFirst",
                "()Ljava/lang/Object;",
                &[],
                e,
            ),
            (vec![], e)
        );
        assert_eq!(
            enhance_jdk_signature(
                type_name("java/util/ArrayList"),
                "removeFirst",
                "()Ljava/lang/Object;",
                &[],
                e,
            ),
            (vec![], Ty::platform_nullable(e))
        );
    }

    /// The classpath path is the same table. A collection-face row and a JDK-only row both apply
    /// to the method they name; an unlisted method does not, and a nullable result is not a
    /// not-null enhancement.
    #[test]
    fn classpath_applies_every_listed_row() {
        let e = formal("E");
        let (parameters, result) = enhance_classpath_jdk_signature(
            type_name("java/util/LinkedList"),
            "removeFirst",
            "()Ljava/lang/Object;",
            &[],
            e,
        )
        .expect("LinkedList.removeFirst is listed");
        assert!(parameters.is_empty());
        assert_eq!(result, e);
        assert!(enhance_classpath_jdk_signature(
            type_name("java/util/ArrayList"),
            "removeFirst",
            "()Ljava/lang/Object;",
            &[],
            e,
        )
        .is_none());
        let value = formal("V");
        let (_, result) = enhance_classpath_jdk_signature(
            type_name("java/util/Map"),
            "putIfAbsent",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            &[formal("K"), value],
            value,
        )
        .expect("Map.putIfAbsent is listed");
        assert_eq!(result, Ty::nullable(value));
        assert!(classpath_jdk_result_is_not_null(
            type_name("java/util/Optional"),
            "get",
            "()Ljava/lang/Object;",
        ));
        assert!(classpath_jdk_result_is_not_null(
            type_name("java/util/Optional"),
            "ofNullable",
            "(Ljava/lang/Object;)Ljava/util/Optional;",
        ));
        assert!(!classpath_jdk_result_is_not_null(
            type_name("java/lang/ref/Reference"),
            "get",
            "()Ljava/lang/Object;",
        ));
        let consumer = Ty::obj_args("java/util/function/Consumer", &[Ty::in_projection(e)]);
        let (parameters, _) = enhance_classpath_jdk_signature(
            type_name("java/util/Iterator"),
            "forEachRemaining",
            "(Ljava/util/function/Consumer;)V",
            &[consumer],
            Ty::Unit,
        )
        .expect("Iterator.forEachRemaining is listed");
        assert_eq!(parameters, [consumer]);
        let bi_consumer = Ty::obj_args(
            "java/util/function/BiConsumer",
            &[Ty::in_projection(formal("K")), Ty::in_projection(value)],
        );
        let (parameters, _) = enhance_classpath_jdk_signature(
            type_name("java/util/Map"),
            "forEach",
            "(Ljava/util/function/BiConsumer;)V",
            &[bi_consumer],
            Ty::Unit,
        )
        .expect("Map.forEach is listed");
        assert_eq!(parameters, [bi_consumer]);
        assert!(classpath_jdk_parameter_rejects_null(
            type_name("java/util/Iterator"),
            "forEachRemaining",
            "(Ljava/util/function/Consumer;)V",
            0,
        ));
        assert!(!classpath_jdk_parameter_rejects_null(
            type_name("java/util/List"),
            "sort",
            "(Ljava/util/Comparator;)V",
            0,
        ));
    }

    /// `Iterator.forEachRemaining` is published on both spellings as the classifier's own formal
    /// `T`, rigid, so a `String` iterator takes `Consumer<in String>` and rejects null.
    #[test]
    fn published_iterator_for_each_remaining_uses_the_classifier_formal() {
        let Some(stdlib) = crate::toolchain::stdlib_jar() else {
            return;
        };
        let Some(jdk) = crate::toolchain::jdk_modules() else {
            return;
        };
        let libraries = crate::jvm::jvm_libraries::JvmLibraries::new(std::sync::Arc::new(
            crate::jvm::classpath::Classpath::new(vec![stdlib, jdk]),
        ))
        .expect("libraries");
        let source = &libraries as &dyn crate::symbol_source::SymbolSource;
        for owner in ["java/util/Iterator", "kotlin/collections/Iterator"] {
            let classifier = source
                .classifier(type_name(owner))
                .unwrap_or_else(|| panic!("missing {owner}"));
            let member = classifier
                .members
                .iter()
                .find(|member| member.name == "forEachRemaining")
                .unwrap_or_else(|| panic!("{owner} has no forEachRemaining"));
            let parameter = member
                .generic_sig
                .as_ref()
                .and_then(|signature| signature.params.first())
                .copied()
                .unwrap_or_else(|| panic!("{owner} forEachRemaining has no generic parameter"));
            let TyKind::Obj(consumer, arguments) = parameter.kind() else {
                panic!("{owner} forEachRemaining parameter is {parameter:?}");
            };
            assert_eq!(
                consumer,
                type_name("java/util/function/Consumer"),
                "{owner}"
            );
            let &[argument] = arguments.as_slice() else {
                panic!("{owner} Consumer arguments are {arguments:?}");
            };
            let TyKind::InProjection(bound) = argument.kind() else {
                panic!("{owner} Consumer argument is {argument:?}");
            };
            let TyKind::TyParam(formal, _) = bound.kind() else {
                panic!("{owner} projection bound is {bound:?}");
            };
            assert_eq!(formal.as_str(), "T", "{owner}");
            assert!(
                !member
                    .call_sig
                    .platform_nullable_params
                    .first()
                    .copied()
                    .unwrap_or(true),
                "{owner} forEachRemaining accepts null"
            );
        }
    }
}
