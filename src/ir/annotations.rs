//! Retained annotation applications on IR declarations and the constants they encode.

use super::{IrConst, Ty, TypeName};

#[cfg(test)]
mod tests;

/// Backend-agnostic retention fact resolved by the frontend.
pub type AnnoRetention = crate::types::AnnotationRetention;

/// A resolved JVM annotation value (`element_value`, JVMS §4.7.16.1) — an annotation argument folded to
/// the constant the class file encodes.
#[derive(Clone, Debug, PartialEq)]
pub enum AnnoValue {
    /// A primitive/`String` constant (encoded by tag `B`/`C`/`D`/`F`/`I`/`J`/`S`/`Z`/`s`).
    Const(IrConst),
    /// An enum constant — tag `e`.
    Enum {
        classifier: TypeName,
        name: String,
        /// The expect enum bound in source when the target realizes a different classifier.
        metadata_classifier: Option<TypeName>,
    },
    /// A class literal `T::class` — tag `c` (its exact type descriptor). The semantic type keeps
    /// array dimensions and component identity until the backend encoding boundary.
    Class(Ty),
    /// A nested annotation instance `A(...)` — tag `@`.
    Annotation(AppliedAnnotation),
    /// An array `[…]` — tag `[`.
    Array(Vec<AnnoValue>),
}

impl AnnoValue {
    pub fn enum_entry(classifier: TypeName, name: String) -> Self {
        Self::Enum {
            classifier,
            name,
            metadata_classifier: None,
        }
    }
}

/// User annotations on one field. Retention remains a semantic fact on each annotation; the backend
/// chooses its physical representation.
#[derive(Clone, Debug)]
pub struct FieldAnnotations {
    pub field: String,
    pub annotations: DeclarationAnnotations,
}

/// One retained annotation application on a declaration. The application payload stays independent
/// of retention so nested annotation values can reuse [`AppliedAnnotation`] without inventing a
/// declaration-retention fact for the nested value.
#[derive(Clone, Debug, PartialEq)]
pub struct RetainedAnnotation {
    pub retention: AnnoRetention,
    pub annotation: AppliedAnnotation,
    pub facts: crate::types::AnnotationSemanticFacts,
}

/// Backend-agnostic annotations on any declaration kind. A HIDDEN-deprecated declaration is
/// identified from these records rather than a separate flag: the annotation IS the fact.
/// User annotations that landed on one PROPERTY. Retention remains semantic until a backend maps
/// the declaration onto its physical representation (a JVM marker method, for example).
#[derive(Clone, Debug)]
pub struct PropertyAnnotations {
    /// Stable source declaration order. This is the declaration identity; `property` is payload and
    /// may be shared by an ordinary property and a member extension property.
    pub source_order: u32,
    pub property: String,
    pub annotations: DeclarationAnnotations,
}

/// Checked applications on a package property's own declaration and its backing field. Accessor
/// applications retain their separate checked accessor identities.
#[derive(Clone, Debug, Default)]
pub struct PackagePropertyAnnotations {
    /// Checked PROPERTY or FIELD destinations declare property metadata annotations. Accessor-only
    /// destinations retain their own flags. Presence is independent of the PROPERTY-site payload.
    pub declares_metadata_annotations: bool,
    pub property: DeclarationAnnotations,
    pub field: DeclarationAnnotations,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeclarationAnnotations {
    retained: Vec<RetainedAnnotation>,
    /// The identities of checked SOURCE applications. They still belong to this declaration
    /// although their payload is absent from class files and Kotlin metadata; a backend may map one
    /// to a physical modifier (`@Synchronized`). Erased optional expectations have no carrier.
    source_applications: Vec<TypeName>,
    /// Every checked application of any retention, in the order the declaration states them,
    /// with its payload: what a KLIB records, since kotlinc's IR keeps SOURCE applications.
    /// Applications of an erased optional expectation and ones a compiler plugin attached after
    /// checking are not among them.
    declared_in_order: Vec<AppliedAnnotation>,
    /// The declaration also carried non-SOURCE `@OptionalExpectation` applications with no actual
    /// on this platform. kotlinc removes them from IR with their `expect` classes, so no class
    /// file or metadata record names them, yet the declaration's metadata flags still report
    /// `hasAnnotations` (kotlinc derives that flag from FIR, before the removal).
    erased_optional_expectations: bool,
    /// A suppressed SOURCE application that remains declaration provenance even though its payload
    /// does not survive retention (suppressed immutable `@Volatile` is such a property). The JVM
    /// uses this provenance to retain the property's empty annotation marker; it does not set
    /// Kotlin metadata's `HAS_ANNOTATIONS` bit.
    suppressed_source_application: bool,
    /// How many trailing `retained` applications a compiler plugin attached after checking. They
    /// reach the class file only: kotlinc serializes metadata from FIR, before its IR plugins run.
    lowered: usize,
}

impl DeclarationAnnotations {
    /// These annotations without the applications of `annotation`.
    pub fn without(&self, annotation: TypeName) -> Self {
        let checked = self.retained.len() - self.lowered;
        let mut retained = Vec::with_capacity(self.retained.len());
        let mut lowered = 0;
        for (index, application) in self.retained.iter().enumerate() {
            if application.annotation.internal == annotation {
                continue;
            }
            lowered += usize::from(index >= checked);
            retained.push(application.clone());
        }
        Self {
            retained,
            lowered,
            ..self.clone()
        }
    }

    pub fn new(annotations: Vec<RetainedAnnotation>) -> Self {
        Self {
            retained: annotations,
            source_applications: Vec::new(),
            declared_in_order: Vec::new(),
            erased_optional_expectations: false,
            suppressed_source_application: false,
            lowered: 0,
        }
    }

    /// Partition checked applications for one declaration: SOURCE payload is dropped, an
    /// optional expectation leaves only the [`Self::declares_annotations`] fact, and every other
    /// application is retained.
    pub fn from_checked<'a>(
        applications: impl IntoIterator<Item = (&'a crate::types::AppliedAnnotation, AppliedAnnotation)>,
    ) -> Self {
        let mut annotations = Self::default();
        for (checked, annotation) in applications {
            annotations.record_checked(checked.retention, annotation, checked.facts);
        }
        annotations
    }

    /// Partition frontend-checked annotation applications into declaration retention buckets.
    pub fn from_checked_applications<'a>(
        applications: impl IntoIterator<Item = &'a crate::types::AppliedAnnotation>,
    ) -> Self {
        Self::from_checked(
            applications
                .into_iter()
                .map(|checked| (checked, AppliedAnnotation::from(checked))),
        )
    }

    /// Folded module declaration applications, paired with the checker's retained policy proof.
    pub fn from_resolved<'a>(
        applications: impl IntoIterator<Item = (&'a crate::types::ResolvedAnnotation, AnnoRetention)>,
    ) -> Self {
        let mut annotations = Self::default();
        for (application, retention) in applications {
            annotations.record_checked(
                retention,
                AppliedAnnotation::from(application),
                application.facts,
            );
        }
        annotations
    }

    fn record_checked(
        &mut self,
        retention: AnnoRetention,
        annotation: AppliedAnnotation,
        facts: crate::types::AnnotationSemanticFacts,
    ) {
        if !facts.optional_expectation {
            self.declared_in_order.push(annotation.clone());
        }
        if retention == AnnoRetention::Source {
            if !facts.optional_expectation {
                self.source_applications.push(annotation.internal);
            }
        } else if facts.optional_expectation {
            self.erased_optional_expectations = true;
        } else {
            self.retained.push(RetainedAnnotation {
                retention,
                annotation,
                facts,
            });
        }
    }

    /// Whether the declaration carries annotation provenance: a retained application, an erased
    /// optional expectation, or ordinary/suppressed SOURCE presence retained for target realization.
    /// Never derive it from [`Self::retains_none`].
    pub fn declares_annotations(&self) -> bool {
        !self.retained.is_empty()
            || !self.source_applications.is_empty()
            || self.erased_optional_expectations
            || self.suppressed_source_application
    }

    /// Whether Kotlin metadata reports `HAS_ANNOTATIONS`. SOURCE provenance can require
    /// a target carrier without making the source declaration annotated in metadata.
    pub(crate) fn declares_metadata_annotations(&self) -> bool {
        self.retained.len() > self.lowered || self.erased_optional_expectations
    }

    /// Whether ordinary SOURCE presence survives independently of its dropped payload.
    pub fn has_source_application(&self) -> bool {
        !self.source_applications.is_empty()
    }

    /// Checked SOURCE-retained annotation classifiers on this declaration, in source order.
    pub fn source_applications(&self) -> &[TypeName] {
        &self.source_applications
    }

    /// Whether a checked application of `annotation`, of any retention, is written on the
    /// declaration.
    pub fn declares(&self, annotation: TypeName) -> bool {
        self.applications()
            .any(|application| application.internal == annotation)
            || self.source_applications.contains(&annotation)
    }

    pub(crate) fn with_suppressed_source_application(mut self, retained: bool) -> Self {
        self.suppressed_source_application = retained;
        self
    }

    /// Whether a suppressed SOURCE application remains part of the declaration's semantic
    /// provenance even though [`Self::retains_none`] is true.
    pub fn has_suppressed_source_application(&self) -> bool {
        self.suppressed_source_application
    }

    /// Append an application a compiler plugin attaches to the declaration after checking.
    pub(crate) fn push(&mut self, annotation: RetainedAnnotation) {
        self.retained.push(annotation);
        self.lowered += 1;
    }

    /// Append an application a compiler plugin attaches after checking that Kotlin metadata
    /// records as well, as kotlinc's metadata declaration registrar adds it: it follows the
    /// checked applications and precedes the plugin's other ones.
    pub fn push_metadata_visible(&mut self, annotation: RetainedAnnotation) {
        let checked = self.retained.len() - self.lowered;
        self.retained.insert(checked, annotation);
    }

    pub fn iter(&self) -> std::slice::Iter<'_, RetainedAnnotation> {
        self.retained.iter()
    }

    pub(super) fn iter_mut(&mut self) -> std::slice::IterMut<'_, RetainedAnnotation> {
        self.retained.iter_mut()
    }

    /// The classes `@Throws` lists, in written order. The annotation is SOURCE-retained, so the JVM
    /// backend reads it from the declared applications, not the retained ones.
    pub fn thrown_classes(&self) -> impl Iterator<Item = Ty> + '_ {
        let throws = crate::types::type_name("kotlin/jvm/Throws");
        self.declared_in_order
            .iter()
            .filter(move |application| application.internal == throws)
            .flat_map(|application| &application.values)
            .filter(|(element, _)| element == "exceptionClasses")
            .flat_map(|(_, value)| match value {
                AnnoValue::Array(items) => items.as_slice(),
                _ => &[],
            })
            .filter_map(|item| match item {
                AnnoValue::Class(class) => Some(*class),
                _ => None,
            })
    }

    /// The checked applications of every retention in declaration order, as a KLIB records them.
    pub fn declared_applications(&self) -> &[AppliedAnnotation] {
        &self.declared_in_order
    }

    /// Every application on the declaration, SOURCE-retained ones included, as a compiler plugin
    /// reads them: the checked ones in declaration order, then those lowering attached.
    pub fn applications_of_every_retention(&self) -> impl Iterator<Item = &AppliedAnnotation> {
        let attached = self.applications().filter(|application| {
            self.declared_in_order
                .iter()
                .all(|declared| declared.internal != application.internal)
        });
        self.declared_in_order.iter().chain(attached)
    }

    /// Applied annotation payloads in declaration order, independent of the physical retention
    /// partition a backend may later require.
    pub fn applications(&self) -> impl Iterator<Item = &AppliedAnnotation> {
        self.retained.iter().map(|retained| &retained.annotation)
    }

    /// The checked applications Kotlin metadata records: [`Self::applications`] without the ones a
    /// compiler plugin attached, save those it made metadata-visible.
    pub(crate) fn checked_applications(&self) -> impl Iterator<Item = &AppliedAnnotation> {
        self.retained[..self.retained.len() - self.lowered]
            .iter()
            .map(|retained| &retained.annotation)
    }

    /// Whether no application survives into the class file. This is a physical fact; whether the
    /// declaration declares annotations is [`Self::declares_annotations`].
    pub fn retains_none(&self) -> bool {
        self.retained.is_empty()
    }

    /// Whether these annotations include `@kotlin.Deprecated` at any level. kotlinc additionally
    /// stamps the classic `Deprecated` class-file attribute on such a declaration, beside the
    /// annotation itself.
    pub fn deprecated(&self) -> bool {
        self.iter()
            .any(|retained| retained.annotation.internal.matches("kotlin/Deprecated"))
    }

    /// Whether these annotations include `@kotlin.Deprecated(level = DeprecationLevel.HIDDEN)`.
    /// kotlinc removes such a declaration from resolution and emits its realization
    /// `ACC_SYNTHETIC`; both facts follow from this one annotation.
    pub fn deprecated_hidden(&self) -> bool {
        self.iter().any(|retained| retained.facts.deprecated_hidden)
    }
}

/// Annotations written on one property's accessors (`@A get()`, `@A set(v)`) and on its setter's
/// value parameter (`set(@A v)`).
#[derive(Clone, Debug, Default)]
pub struct AccessorAnnotations {
    pub getter: DeclarationAnnotations,
    pub setter: DeclarationAnnotations,
    pub setter_parameter: DeclarationAnnotations,
}

impl AccessorAnnotations {
    pub fn declares_annotations(&self) -> bool {
        self.getter.declares_annotations()
            || self.setter.declares_annotations()
            || self.setter_parameter.declares_annotations()
    }
}

/// A frontend-checked annotation argument, as the constant the backends encode.
impl From<&crate::types::AnnotationValue> for AnnoValue {
    fn from(value: &crate::types::AnnotationValue) -> Self {
        use crate::types::AnnotationValue;
        match value {
            AnnotationValue::Int(value) => AnnoValue::Const(IrConst::Int(*value)),
            AnnotationValue::Byte(value) => AnnoValue::Const(IrConst::Byte(*value)),
            AnnotationValue::Short(value) => AnnoValue::Const(IrConst::Short(*value)),
            AnnotationValue::Long(value) => AnnoValue::Const(IrConst::Long(*value)),
            AnnotationValue::UByte(value) => AnnoValue::Const(IrConst::UByte(*value)),
            AnnotationValue::UShort(value) => AnnoValue::Const(IrConst::UShort(*value)),
            AnnotationValue::UInt(value) => AnnoValue::Const(IrConst::UInt(*value)),
            AnnotationValue::ULong(value) => AnnoValue::Const(IrConst::ULong(*value)),
            AnnotationValue::Float(value) => AnnoValue::Const(IrConst::Float(*value)),
            AnnotationValue::Double(value) => AnnoValue::Const(IrConst::Double(*value)),
            AnnotationValue::Boolean(value) => AnnoValue::Const(IrConst::Boolean(*value)),
            AnnotationValue::Char(value) => AnnoValue::Const(IrConst::Char(*value)),
            AnnotationValue::String(value) => AnnoValue::Const(IrConst::String(value.clone())),
            AnnotationValue::Enum(internal, constant) => {
                AnnoValue::enum_entry(*internal, constant.clone())
            }
            AnnotationValue::Class(ty) => AnnoValue::Class(*ty),
            AnnotationValue::Annotation {
                internal,
                values,
                written,
            } => AnnoValue::Annotation(AppliedAnnotation {
                internal: *internal,
                written_order: written.as_ref().map(|written| written.order.clone()),
                source_line: written.as_ref().map_or(0, |written| written.line),
                values: values
                    .iter()
                    .map(|(name, value)| (name.clone(), AnnoValue::from(value)))
                    .collect(),
            }),
            AnnotationValue::Array(values) => {
                AnnoValue::Array(values.iter().map(AnnoValue::from).collect())
            }
        }
    }
}

/// A checked source annotation application, as the applied annotation the backends encode.
impl From<&crate::types::AppliedAnnotation> for AppliedAnnotation {
    fn from(annotation: &crate::types::AppliedAnnotation) -> Self {
        Self {
            internal: annotation.internal,
            written_order: Some(annotation.written.order.clone()),
            source_line: annotation.written.line,
            values: annotation
                .values
                .iter()
                .map(|(name, value)| (name.clone(), AnnoValue::from(value)))
                .collect(),
        }
    }
}

/// A provider-normalized annotation application (a checked source one, or one decoded from a
/// dependency), as the applied annotation the backends encode.
impl From<&crate::types::ResolvedAnnotation> for AppliedAnnotation {
    fn from(annotation: &crate::types::ResolvedAnnotation) -> Self {
        Self {
            internal: annotation.annotation,
            written_order: annotation
                .written
                .as_ref()
                .map(|written| written.order.clone()),
            source_line: annotation
                .written
                .as_ref()
                .map_or(0, |written| written.line),
            values: annotation
                .arguments
                .iter()
                .map(|(name, value)| (name.clone(), AnnoValue::from(value)))
                .collect(),
        }
    }
}

/// An applied annotation (`@Anno(...)`) to encode into a `RuntimeVisibleAnnotations` attribute.
#[derive(Clone, Debug, PartialEq)]
pub struct AppliedAnnotation {
    /// The annotation type's internal name (`Anno`).
    pub internal: TypeName,
    /// `element_value_pairs`: `(element_name, value)` in declaration order.
    pub values: Vec<(String, AnnoValue)>,
    /// Written arguments as indices into `values`, in source order. An omitted materialized
    /// vararg is absent here. Metadata writes these first, then unwritten values; class-file
    /// annotation attributes keep declaration order. Providers and generated applications with
    /// no written form retain their stored order through `None`.
    pub written_order: Option<Box<[u16]>>,
    /// The line of the source application, where code constructing it is attributed; 0 when it
    /// was not written in source.
    pub source_line: u32,
}
