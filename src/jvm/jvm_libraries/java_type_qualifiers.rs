//! JSR-305 type qualifiers a Java library declares for itself: nicknames (`@TypeQualifierNickname`)
//! and container defaults (`@ParametersAreNonnullByDefault`, `@TypeQualifierDefault`).
//!
//! Each applies at the level `-Xjsr305` and `@UnderMigration` give it, and only `strict` changes a
//! type. The result is written into the member's stated nullability, so every consumer of a class
//! file reads it as it reads an annotation on the member itself.

use std::sync::Arc;

use super::JvmLibraries;
use crate::fx_hash::HashMap;
use crate::jvm::classreader::{ClassInfo, FieldSig, MethodSig};
use crate::jvm::java_nullability_qualifiers::nullability_qualifier;
use crate::jvm::jsr305::ReportLevel;
use crate::jvm::JavaNullability;
use crate::types::{type_name, AnnotationValue, ResolvedAnnotation, TypeName};

/// Classes already read with the qualifiers their declarations and containers state.
#[derive(Default)]
pub(super) struct QualifiedJavaClasses(
    crate::worker_cells::SharedCell<HashMap<TypeName, Arc<ClassInfo>>>,
);

/// How many nicknames may name one another before the chain is taken to be a cycle.
const NICKNAME_DEPTH: u8 = 8;

struct Names {
    nickname: TypeName,
    default: TypeName,
    under_migration: TypeName,
    nonnull: TypeName,
    check_for_null: TypeName,
    recently_nonnull: TypeName,
    recently_nullable: TypeName,
    parameters_nonnull: TypeName,
    parameters_nullable: TypeName,
}

fn names() -> &'static Names {
    static NAMES: std::sync::OnceLock<Names> = std::sync::OnceLock::new();
    NAMES.get_or_init(|| Names {
        nickname: type_name("javax/annotation/meta/TypeQualifierNickname"),
        default: type_name("javax/annotation/meta/TypeQualifierDefault"),
        under_migration: type_name("kotlin/annotations/jvm/UnderMigration"),
        nonnull: type_name("javax/annotation/Nonnull"),
        check_for_null: type_name("javax/annotation/CheckForNull"),
        recently_nonnull: type_name("androidx/annotation/RecentlyNonNull"),
        recently_nullable: type_name("androidx/annotation/RecentlyNullable"),
        parameters_nonnull: type_name("javax/annotation/ParametersAreNonnullByDefault"),
        parameters_nullable: type_name("javax/annotation/ParametersAreNullableByDefault"),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    Result,
    Parameter,
    Field,
}

/// What a qualifier states and whether it is only reported (kotlinc's `warn` level).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Qualifier {
    nullability: JavaNullability,
    warns: bool,
}

impl Qualifier {
    fn strict(nullability: JavaNullability) -> Self {
        Self {
            nullability,
            warns: false,
        }
    }

    /// `None` when `level` ignores the annotation.
    fn at(nullability: JavaNullability, level: ReportLevel) -> Option<Self> {
        (level != ReportLevel::Ignore).then_some(Self {
            nullability,
            warns: level == ReportLevel::Warn,
        })
    }

    /// The nullability the declared type takes.
    fn enhances(self) -> Option<JavaNullability> {
        (!self.warns).then_some(self.nullability)
    }

    fn warns_on_null(self) -> bool {
        self.warns && self.nullability == JavaNullability::NotNull
    }

    fn warns_nullable(self) -> bool {
        self.warns && self.nullability == JavaNullability::Nullable
    }
}

/// What [`JvmLibraries::method_qualifiers`] states for one method.
struct MethodQualifiers {
    result: Option<JavaNullability>,
    result_warns: bool,
    parameters: Vec<Option<JavaNullability>>,
    parameter_warns: Vec<bool>,
}

/// The nullability an unannotated declaration takes from its containers.
#[derive(Clone, Copy, Default)]
struct Defaults {
    result: Option<Qualifier>,
    parameter: Option<Qualifier>,
    field: Option<Qualifier>,
}

impl Defaults {
    fn get_mut(&mut self, position: Position) -> &mut Option<Qualifier> {
        match position {
            Position::Result => &mut self.result,
            Position::Parameter => &mut self.parameter,
            Position::Field => &mut self.field,
        }
    }
}

impl JvmLibraries {
    /// `class` with the nickname and default qualifiers written into its members' nullability. A
    /// Kotlin class states its own types and is returned unchanged.
    pub(super) fn java_qualified_class(&self, class: Arc<ClassInfo>) -> Arc<ClassInfo> {
        if class.meta.is_present() {
            return class;
        }
        let name = class.this_class;
        if let Some(qualified) = self.qualified_java_classes.0.borrow().get(&name) {
            return qualified.clone();
        }
        let qualified = self.qualify_java_class(&class).map_or(class, Arc::new);
        self.qualified_java_classes
            .0
            .borrow_mut()
            .insert(name, qualified.clone());
        qualified
    }

    fn qualify_java_class(&self, class: &ClassInfo) -> Option<ClassInfo> {
        let containers = self.class_defaults(class);
        let fields: Vec<(Option<JavaNullability>, bool)> = class
            .fields
            .iter()
            .map(|field| self.field_qualifier(field, containers))
            .collect();
        let methods: Vec<_> = class
            .methods
            .iter()
            .map(|method| self.method_qualifiers(method, containers))
            .collect();
        let unchanged = class
            .fields
            .iter()
            .zip(&fields)
            .all(|(field, stated)| (field.nullability, field.warns_nullable) == *stated)
            && class.methods.iter().zip(&methods).all(|(method, stated)| {
                method.return_nullability == stated.result
                    && method.return_warns_nullable == stated.result_warns
                    && method.parameter_nullability == stated.parameters
                    && method.parameter_warns_on_null == stated.parameter_warns
            });
        if unchanged {
            return None;
        }
        let mut qualified = class.clone();
        for (field, stated) in qualified.fields.iter_mut().zip(fields) {
            (field.nullability, field.warns_nullable) = stated;
        }
        for (method, stated) in qualified.methods.iter_mut().zip(methods) {
            method.return_nullability = stated.result;
            method.return_warns_nullable = stated.result_warns;
            method.parameter_nullability = stated.parameters;
            method.parameter_warns_on_null = stated.parameter_warns;
        }
        Some(qualified)
    }

    /// The qualifier `field` takes, and whether it only warns that the field may be `null`.
    fn field_qualifier(
        &self,
        field: &FieldSig,
        containers: Defaults,
    ) -> (Option<JavaNullability>, bool) {
        let defaults = self.merged_defaults(containers, field.annotations.iter().copied());
        let qualifier = field.nullability.map(Qualifier::strict).or_else(|| {
            self.recently_nullable(&field.annotations)
                .or_else(|| self.declared_nickname(&field.annotations))
                .or(defaults.field)
        });
        (
            qualifier.and_then(Qualifier::enhances),
            qualifier.is_some_and(Qualifier::warns_nullable),
        )
    }

    /// The result and parameter qualifiers of `method`, and where they only warn.
    fn method_qualifiers(&self, method: &MethodSig, containers: Defaults) -> MethodQualifiers {
        let defaults = self.merged_defaults(containers, method.annotations.iter().copied());
        let result_qualifier = method
            .return_nullability
            .map(Qualifier::strict)
            .or_else(|| {
                self.recently_nullable(&method.annotations)
                    .or_else(|| self.declared_nickname(&method.annotations))
                    .or(defaults.result)
            });
        let result = result_qualifier.and_then(Qualifier::enhances);
        let result_warns = result_qualifier.is_some_and(Qualifier::warns_nullable);
        let arity = crate::jvm::names::parse_method_descriptor(&method.descriptor)
            .map_or(0, |(parameters, _)| parameters.len());
        let qualifiers = (0..arity.max(method.parameter_nullability.len()))
            .map(|index| {
                let stated = method.parameter_nullability.get(index).copied().flatten();
                if let Some(nullability) = stated {
                    return Some(Qualifier::strict(nullability));
                }
                method
                    .parameter_annotations
                    .get(index)
                    .and_then(|annotations| {
                        self.recently_nonnull(annotations)
                            .or_else(|| self.declared_nickname(annotations))
                    })
                    .or(defaults.parameter)
            })
            .collect::<Vec<_>>();
        let parameters = qualifiers
            .iter()
            .map(|qualifier| qualifier.and_then(Qualifier::enhances))
            .collect::<Vec<_>>();
        // A list that states nothing stays as it was read.
        let parameters = if parameters.iter().all(Option::is_none) {
            method.parameter_nullability.clone()
        } else {
            parameters
        };
        let mut warns = qualifiers
            .iter()
            .map(|qualifier| qualifier.is_some_and(Qualifier::warns_on_null))
            .collect::<Vec<_>>();
        if !warns.contains(&true) {
            warns.clear();
        }
        MethodQualifiers {
            result,
            result_warns,
            parameters,
            parameter_warns: warns,
        }
    }

    /// androidx's `@RecentlyNullable`, which kotlinc reports only.
    fn recently_nullable(&self, annotations: &[TypeName]) -> Option<Qualifier> {
        annotations
            .contains(&names().recently_nullable)
            .then_some(Qualifier {
                nullability: JavaNullability::Nullable,
                warns: true,
            })
    }

    /// androidx's `@RecentlyNonNull`, which kotlinc reports only.
    fn recently_nonnull(&self, annotations: &[TypeName]) -> Option<Qualifier> {
        annotations
            .contains(&names().recently_nonnull)
            .then_some(Qualifier {
                nullability: JavaNullability::NotNull,
                warns: true,
            })
    }

    /// The defaults in force inside `class`: its package's, then each enclosing class's from the
    /// outermost in, then its own.
    fn class_defaults(&self, class: &ClassInfo) -> Defaults {
        let mut chain: Vec<Arc<ClassInfo>> = Vec::new();
        let mut current = class;
        while let Some(outer) = current
            .inner_class_self()
            .and_then(|entry| entry.outer.as_deref())
            .map(type_name)
            .filter(|&outer| outer != current.this_class)
            .and_then(|outer| self.cp.find_name(outer))
        {
            chain.push(outer);
            current = chain.last().expect("just pushed");
        }
        let mut defaults = Defaults::default();
        if let Some(package) = self.cp.java_package_info(class.declaring_package()) {
            defaults = self.merged_defaults(defaults, identities(&package.annotations));
        }
        for outer in chain.iter().rev() {
            defaults = self.merged_defaults(defaults, identities(&outer.annotations));
        }
        self.merged_defaults(defaults, identities(&class.annotations))
    }

    /// `outer` overridden by the defaults one container's `annotations` declare. Two that disagree
    /// about a position state nothing for it.
    fn merged_defaults(
        &self,
        mut outer: Defaults,
        annotations: impl Iterator<Item = TypeName>,
    ) -> Defaults {
        let mut stated: Vec<(Position, Qualifier)> = Vec::new();
        for annotation in annotations {
            if let Some((qualifier, positions)) = self.declared_default(annotation) {
                stated.extend(positions.into_iter().map(|position| (position, qualifier)));
            }
        }
        for position in [Position::Result, Position::Parameter, Position::Field] {
            let mut values = stated
                .iter()
                .filter(|(other, _)| *other == position)
                .map(|&(_, qualifier)| qualifier);
            if let Some(first) = values.next() {
                if values.all(|other| other == first) {
                    *outer.get_mut(position) = Some(first);
                }
            }
        }
        outer
    }

    /// The default `annotation` declares for its container, unless it is ignored.
    fn declared_default(&self, annotation: TypeName) -> Option<(Qualifier, Vec<Position>)> {
        let names = names();
        let built_in = if annotation == names.parameters_nonnull {
            Some(JavaNullability::NotNull)
        } else if annotation == names.parameters_nullable {
            Some(JavaNullability::Nullable)
        } else {
            None
        };
        if let Some(nullability) = built_in {
            let class = self.cp.find_name(annotation);
            let level = self.report_level(annotation, class.as_deref());
            return Qualifier::at(nullability, level)
                .map(|qualifier| (qualifier, vec![Position::Parameter]));
        }
        let class = self.cp.find_name(annotation)?;
        let applicability = class
            .annotations
            .iter()
            .find(|meta| meta.annotation == names.default)?;
        let (qualifier, nullability) = class
            .annotations
            .iter()
            .find_map(|meta| self.type_qualifier(meta, NICKNAME_DEPTH))?;
        let level = self
            .stated_level(annotation, Some(&class))
            .unwrap_or_else(|| {
                let qualifier_class = self.cp.find_name(qualifier);
                self.report_level(qualifier, qualifier_class.as_deref())
            });
        Some((Qualifier::at(nullability, level)?, positions(applicability)))
    }

    /// What the first nickname among `annotations` that is not ignored states.
    fn declared_nickname(&self, annotations: &[TypeName]) -> Option<Qualifier> {
        annotations.iter().find_map(|&annotation| {
            let class = self.cp.find_name(annotation)?;
            if !is_nickname(&class) {
                return None;
            }
            let level = self.report_level(annotation, Some(&class));
            class
                .annotations
                .iter()
                .find_map(|meta| self.type_qualifier(meta, NICKNAME_DEPTH))
                .and_then(|(_, nullability)| Qualifier::at(nullability, level))
        })
    }

    /// The JSR-305 qualifier `meta` is or nicknames, with the nullability it states.
    fn type_qualifier(
        &self,
        meta: &ResolvedAnnotation,
        depth: u8,
    ) -> Option<(TypeName, JavaNullability)> {
        let names = names();
        if meta.annotation == names.nonnull || meta.annotation == names.check_for_null {
            let when = meta
                .arguments
                .iter()
                .find_map(|(element, value)| match value {
                    AnnotationValue::Enum(_, constant) if element == "when" => {
                        Some(constant.as_str())
                    }
                    _ => None,
                });
            return nullability_qualifier(meta.annotation, when)
                .map(|qualifier| (meta.annotation, qualifier.nullability));
        }
        let depth = depth.checked_sub(1)?;
        let class = self.cp.find_name(meta.annotation)?;
        if !is_nickname(&class) {
            return None;
        }
        class
            .annotations
            .iter()
            .find_map(|meta| self.type_qualifier(meta, depth))
    }

    fn report_level(&self, annotation: TypeName, class: Option<&ClassInfo>) -> ReportLevel {
        self.stated_level(annotation, class)
            .unwrap_or_else(|| self.jsr305.global())
    }

    /// The level stated for `annotation` itself, by the command line or by `@UnderMigration`.
    fn stated_level(&self, annotation: TypeName, class: Option<&ClassInfo>) -> Option<ReportLevel> {
        if let Some(level) = self.jsr305.stated(annotation) {
            return Some(level);
        }
        let status = class?
            .annotations
            .iter()
            .find(|meta| meta.annotation == names().under_migration)?
            .arguments
            .iter()
            .find_map(|(_, value)| match value {
                AnnotationValue::Enum(_, constant) => Some(constant.as_str()),
                _ => None,
            })?;
        let declared = match status {
            "STRICT" => ReportLevel::Strict,
            "WARN" => ReportLevel::Warn,
            "IGNORE" => ReportLevel::Ignore,
            _ => return None,
        };
        Some(self.jsr305.migration().unwrap_or(declared))
    }
}

fn identities(annotations: &[ResolvedAnnotation]) -> impl Iterator<Item = TypeName> + '_ {
    annotations.iter().map(|annotation| annotation.annotation)
}

fn is_nickname(class: &ClassInfo) -> bool {
    identities(&class.annotations).any(|annotation| annotation == names().nickname)
}

/// The positions a `@TypeQualifierDefault`'s `ElementType`s name. A `TYPE_USE` default covers
/// every one of them.
fn positions(applicability: &ResolvedAnnotation) -> Vec<Position> {
    let mut positions = Vec::new();
    for (_, value) in &applicability.arguments {
        let elements = match value {
            AnnotationValue::Array(elements) => elements.as_slice(),
            single => std::slice::from_ref(single),
        };
        for element in elements {
            let AnnotationValue::Enum(_, constant) = element else {
                continue;
            };
            match constant.as_str() {
                "METHOD" => positions.push(Position::Result),
                "PARAMETER" => positions.push(Position::Parameter),
                "FIELD" => positions.push(Position::Field),
                "TYPE_USE" => {
                    positions.extend([Position::Result, Position::Parameter, Position::Field])
                }
                _ => {}
            }
        }
    }
    positions
}
