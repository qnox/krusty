//! Annotation declarations and applications as consumers of checked facts read them.

use super::{AnnotationValue, PropertyAnnotationSite, Ty};

/// What constructing an annotation needs of its class: its elements in declaration order, and the
/// value each element with a recorded default takes.
#[derive(Clone, Debug)]
pub struct AnnotationClassShape {
    pub members: Vec<(String, Ty)>,
    pub defaults: Vec<Option<AnnotationValue>>,
    /// The provider's identity of the class's constructor, as the raw dependency callable id a
    /// construction of it targets.
    pub constructor: Option<u32>,
}

/// How a checked source application was written, beyond the values it folded to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenAnnotation {
    /// The annotation class's name as the source wrote it: its last segment, an import alias's
    /// name when the source used one. For rendering only; the application's identity is resolved.
    pub short_name: Box<str>,
    /// The use-site target written before the annotation's name (`@get:A`), if any. A nested
    /// annotation has none.
    pub use_site: Option<PropertyAnnotationSite>,
    /// The arguments the application wrote, as indices into its declaration-ordered arguments, in
    /// the order the source wrote them; a `vararg` element once, where its first value is. An
    /// argument absent here was not written: an omitted Kotlin `vararg` element folds to an empty
    /// array all the same.
    pub order: Box<[u16]>,
    /// The source line the application begins on, where its construction is attributed; 0 when
    /// unknown.
    pub line: u32,
}
