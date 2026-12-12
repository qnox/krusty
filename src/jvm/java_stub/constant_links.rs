//! Deferred Java static field initializer references in a mixed source module.

use super::{MemberTypeLookup, Resolver, TypeVariables, ACC_FINAL, ACC_STATIC};
use crate::java_source::{
    resolve_internal_name, FileCtx, JavaConstExpr, JavaConstName, JavaConstant,
    JavaFieldInitializer, RawDecl,
};
use crate::libraries::{LibConst, LibraryConst};

/// One checked Java header field initialized by a constant expression that reads other fields.
/// The destination uses its physical descriptor. Each name the expression reads retains its Java
/// import scope until the caller can resolve it against both Java headers and Kotlin declarations.
pub(crate) struct JavaSourceConstantLink {
    pub(crate) owner: String,
    pub(crate) name: String,
    pub(crate) descriptor: String,
    expression: JavaConstExpr,
    references: Vec<JavaConstantReference>,
}

/// A field a constant expression reads: the class that declares it, and its name.
pub(crate) struct JavaConstantReference {
    id: u32,
    target_owner: JavaConstantQualifier,
    pub(crate) target: String,
}

impl JavaSourceConstantLink {
    /// The value of the initializer, `None` until every field it reads has a value. `read` maps a
    /// referenced field to its constant.
    pub(crate) fn evaluate(
        &self,
        read: &mut dyn FnMut(&JavaConstantReference) -> Option<LibraryConst>,
    ) -> Option<LibConst> {
        let value = self.expression.evaluate(&mut |name| {
            let reference = self
                .references
                .iter()
                .find(|reference| reference.id == name.id)?;
            JavaConstant::from_library_constant(&read(reference)?)
        })?;
        value
            .field_constant(&self.descriptor)
            .and_then(JavaConstant::library_value)
    }
}

impl JavaConstantReference {
    pub(crate) fn resolve_target(
        &self,
        exists: &impl Fn(&str) -> bool,
        all_file_classes_available: bool,
    ) -> Option<String> {
        match &self.target_owner {
            JavaConstantQualifier::Lexical(owner) => Some(owner.clone()),
            JavaConstantQualifier::Scoped { context, name } => {
                let owner =
                    resolve_internal_name(&context.package, &context.imports, name, exists)?;
                // A later file-class name may preempt a wildcard or implicit import. An exact
                // selection can supply a constant needed to finish another file's annotations.
                (all_file_classes_available || fixed_qualifier_binding(context, name, &owner))
                    .then_some(owner)
            }
        }
    }
}

enum JavaConstantQualifier {
    Lexical(String),
    Scoped { context: FileCtx, name: String },
}

fn fixed_qualifier_binding(context: &FileCtx, name: &str, owner: &str) -> bool {
    let owner_package = owner.rsplit_once('/').map_or("", |(package, _)| package);
    if owner_package == context.package || (name.contains('.') && owner == name.replace('.', "/")) {
        return true;
    }
    let head = name.split('.').next().unwrap_or(name);
    context.imports.iter().any(|import| {
        !import.is_static && !import.wildcard && import.path.rsplit('.').next() == Some(head)
    })
}

impl Resolver<'_> {
    pub(super) fn constant_links(
        &self,
        declaration: &RawDecl,
        type_variables: &TypeVariables<'_>,
    ) -> Vec<JavaSourceConstantLink> {
        declaration
            .fields
            .iter()
            .enumerate()
            .filter_map(|(index, (name, ty, access, initializer))| {
                let JavaFieldInitializer(expression) = initializer.as_ref()?;
                expression.names().next()?;
                if !declaration.is_interface()
                    && access & (ACC_STATIC | ACC_FINAL) != (ACC_STATIC | ACC_FINAL)
                {
                    return None;
                }
                if declaration
                    .fields
                    .iter()
                    .filter(|(candidate, ..)| candidate == name)
                    .nth(1)
                    .is_some()
                {
                    return None;
                }
                let descriptor = self.desc(ty, type_variables)?;
                if !matches!(
                    descriptor.as_str(),
                    "Z" | "B" | "S" | "C" | "I" | "J" | "F" | "D" | "Ljava/lang/String;"
                ) {
                    return None;
                }
                let references = expression
                    .names()
                    .map(|read| self.constant_reference(declaration, type_variables, index, read))
                    .collect::<Option<Vec<_>>>()?;
                Some(JavaSourceConstantLink {
                    owner: declaration.internal.clone(),
                    name: name.clone(),
                    descriptor,
                    expression: expression.clone(),
                    references,
                })
            })
            .collect()
    }

    /// Bind one name of the initializer of `declaration.fields[index]`, or `None` when this header
    /// pass cannot prove which field it denotes.
    fn constant_reference(
        &self,
        declaration: &RawDecl,
        type_variables: &TypeVariables<'_>,
        index: usize,
        read: JavaConstName<'_>,
    ) -> Option<JavaConstantReference> {
        let target_owner = match read.qualifier {
            None => {
                // A simple name referring to a later field in the same class is an illegal
                // forward reference. Leave inherited and statically imported names to the
                // full Java name resolver rather than guessing their owner.
                declaration.fields[..index]
                    .iter()
                    .any(|(name, ..)| name == read.name)
                    .then(|| JavaConstantQualifier::Lexical(declaration.internal.clone()))?
            }
            Some(qualifier) => {
                let head = qualifier.split('.').next()?;
                // This header pass can rule out a value qualifier only when it can
                // account for every visible field with this spelling.
                if type_variables.contains(head)
                    || declaration.fields.iter().any(|(name, ..)| name == head)
                    || declaration.enum_constants.iter().any(|name| name == head)
                    || declaration
                        .record_components
                        .iter()
                        .any(|(name, ..)| name == head)
                    || declaration.superclass.is_some()
                    || !declaration.interfaces.is_empty()
                    || declaration.outer_internal.is_some()
                    || self.ctx.imports.iter().any(|import| {
                        import.is_static
                            && (import.wildcard || import.path.rsplit('.').next() == Some(head))
                    })
                {
                    return None;
                }
                if self
                    .lexical_owners()
                    .any(|owner| !matches!(self.member_type(owner, head), MemberTypeLookup::Absent))
                {
                    JavaConstantQualifier::Lexical(self.internal_of_with_depth(qualifier)?.internal)
                } else {
                    JavaConstantQualifier::Scoped {
                        context: self.ctx.clone(),
                        name: qualifier.to_owned(),
                    }
                }
            }
        };
        Some(JavaConstantReference {
            id: read.id,
            target_owner,
            target: read.name.to_owned(),
        })
    }
}
