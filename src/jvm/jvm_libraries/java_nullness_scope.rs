//! JSpecify default nullness of a Java declaration's enclosing scopes.

use super::JvmLibraries;
use crate::fx_hash::HashMap;
use crate::jvm::classreader::{ClassInfo, MethodSig};
use crate::types::{type_name, TypeName};

#[derive(Default)]
pub(super) struct JavaPackageNullness(
    crate::worker_cells::SharedCell<HashMap<TypeName, JavaNullnessScope>>,
);

impl JavaPackageNullness {
    fn get(
        &self,
        classpath: &crate::jvm::classpath::Classpath,
        package: TypeName,
    ) -> JavaNullnessScope {
        if let Some(scope) = self.0.borrow().get(&package).copied() {
            return scope;
        }
        let scope = classpath
            .java_package_info(package)
            .and_then(|declaration| {
                JavaNullnessScope::from_annotations(
                    declaration
                        .annotations
                        .iter()
                        .map(|annotation| annotation.annotation),
                )
            })
            .unwrap_or_default();
        self.0.borrow_mut().insert(package, scope);
        scope
    }
}

/// The default for an unannotated type use. A marked type variable still admits the
/// nullability of its substitution, unlike an explicitly non-null type variable.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum JavaNullnessScope {
    #[default]
    Unmarked,
    Marked,
}

impl JavaNullnessScope {
    fn from_annotations(annotations: impl Iterator<Item = TypeName>) -> Option<Self> {
        let mut annotations = annotations.peekable();
        annotations.peek()?;
        static SCOPES: std::sync::OnceLock<[TypeName; 3]> = std::sync::OnceLock::new();
        let &[marked, previously_marked, unmarked] = SCOPES.get_or_init(|| {
            [
                type_name("org/jspecify/annotations/NullMarked"),
                type_name("org/jspecify/nullness/NullMarked"),
                type_name("org/jspecify/annotations/NullUnmarked"),
            ]
        });
        let mut result = None;
        for annotation in annotations {
            if annotation == unmarked {
                return Some(Self::Unmarked);
            }
            if annotation == marked || annotation == previously_marked {
                result = Some(Self::Marked);
            }
        }
        result
    }

    pub(super) fn for_method(self, method: &MethodSig) -> Self {
        Self::from_annotations(method.annotations.iter().copied()).unwrap_or(self)
    }
}

impl JvmLibraries {
    pub(super) fn java_nullness_scope(&self, class: &ClassInfo) -> JavaNullnessScope {
        if class.meta.is_present() {
            return JavaNullnessScope::Unmarked;
        }
        let mut enclosing = None;
        loop {
            let declaration = enclosing.as_deref().unwrap_or(class);
            if let Some(scope) = JavaNullnessScope::from_annotations(
                declaration
                    .annotations
                    .iter()
                    .map(|annotation| annotation.annotation),
            ) {
                return scope;
            }
            enclosing = declaration
                .inner_class_self()
                .and_then(|entry| entry.outer.as_deref())
                .map(type_name)
                .filter(|&owner| owner != declaration.this_class)
                .and_then(|owner| self.cp.find_name(owner));
            if enclosing.is_none() {
                break;
            }
        }
        self.java_package_nullness
            .get(&self.cp, class.declaring_package())
    }
}
