//! Declaration annotation queries over the selected classpath class file.
//!
//! Classreader owns decoding; JVM symbol providers own annotation interpretation. These queries
//! borrow the existing classpath and leave its class/field records and caches unchanged.

use super::Classpath;
use crate::jvm::classreader::{self, FieldAnnotations, MethodAnnotationTable, MethodAnnotations};
use crate::types::{ResolvedAnnotation, TypeName};
use crate::worker_cells::SharedCell;

/// Each class's method annotation table, `None` for a class without a readable class file. Library
/// registration asks for the annotations of every method of a class in turn, so the class file is
/// read and its constant pool parsed once per class instead of once per method.
pub(super) type MethodAnnotationTables =
    SharedCell<crate::lru::LruCache<TypeName, Option<std::sync::Arc<MethodAnnotationTable>>>>;

struct DeclarationAnnotations<'a> {
    classpath: &'a Classpath,
}

impl DeclarationAnnotations<'_> {
    fn class_bytes(&self, internal: TypeName) -> Option<Vec<u8>> {
        let internal = crate::jvm::jvm_class_map::to_jvm_type_name(internal);
        self.classpath
            .class_bytes(crate::jvm::names::classfile_internal_name_of(internal))
    }

    fn method(
        &self,
        internal: TypeName,
        name: &str,
        descriptor: &str,
    ) -> Option<Vec<ResolvedAnnotation>> {
        let table = self.method_table(internal)?;
        let applications = table.method(name, descriptor)?;
        Some(
            applications
                .iter()
                .map(|(_, application)| application.clone())
                .collect(),
        )
    }

    fn method_table(&self, internal: TypeName) -> Option<std::sync::Arc<MethodAnnotationTable>> {
        if let Some(cached) = self
            .classpath
            .method_annotation_tables
            .borrow_mut()
            .get(&internal)
        {
            return cached.clone();
        }
        let table = self
            .class_bytes(internal)
            .and_then(|bytes| MethodAnnotationTable::read(&bytes))
            .map(std::sync::Arc::new);
        self.classpath
            .method_annotation_tables
            .borrow_mut()
            .insert(internal, table.clone());
        table
    }

    fn fields(&self, internal: TypeName) -> Option<Vec<FieldAnnotations>> {
        let bytes = self.class_bytes(internal)?;
        classreader::field_annotations(&bytes).ok()
    }

    fn methods(&self, internal: TypeName) -> Option<Vec<MethodAnnotations>> {
        let bytes = self.class_bytes(internal)?;
        classreader::method_annotations(&bytes).ok()
    }
}

impl Classpath {
    /// Annotations and their arguments on the exact named method of `internal`.
    pub fn method_annotations(
        &self,
        internal: TypeName,
        name: &str,
        descriptor: &str,
    ) -> Option<Vec<ResolvedAnnotation>> {
        DeclarationAnnotations { classpath: self }.method(internal, name, descriptor)
    }

    /// Annotations and their arguments on each annotated field of `internal`, read from its class
    /// file. Returns `None` when the class has no readable class file.
    pub(in crate::jvm) fn class_field_annotations(
        &self,
        internal: TypeName,
    ) -> Option<Vec<FieldAnnotations>> {
        DeclarationAnnotations { classpath: self }.fields(internal)
    }

    /// Annotations and their arguments on each method of `internal`, read from its class file.
    /// Returns `None` when the class has no readable class file.
    pub(in crate::jvm) fn class_method_annotations(
        &self,
        internal: TypeName,
    ) -> Option<Vec<MethodAnnotations>> {
        DeclarationAnnotations { classpath: self }.methods(internal)
    }
}
