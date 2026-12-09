//! Deferred Java static field initializer references in a mixed source module.

use super::{MemberTypeLookup, Resolver, TypeVariables, ACC_FINAL, ACC_STATIC};
use crate::java_source::{
    resolve_internal_name, FileCtx, JavaConstant, JavaFieldInitializer, JavaFieldReference, RawDecl,
};
use crate::libraries::{LibConst, LibraryConst};

type Initializer = JavaFieldInitializer<SelectedJavaFieldReference>;

pub(crate) struct JavaSourceConstantLink {
    pub(crate) owner: String,
    pub(crate) name: String,
    pub(crate) descriptor: String,
    initializer: Initializer,
}

impl JavaSourceConstantLink {
    pub(crate) fn evaluate(
        &self,
        resolve: impl Fn(&SelectedJavaFieldReference) -> Option<LibraryConst>,
    ) -> Option<LibConst> {
        fn evaluate(
            initializer: &Initializer,
            resolve: &impl Fn(&SelectedJavaFieldReference) -> Option<LibraryConst>,
        ) -> Option<JavaConstant> {
            match initializer {
                Initializer::Literal(value) => Some(value.clone()),
                Initializer::FieldReference(reference) => {
                    JavaConstant::from_library_constant(&resolve(reference)?)
                }
                Initializer::Sum(terms) => {
                    let (first, rest) = terms.split_first()?;
                    rest.iter()
                        .try_fold(evaluate(first, resolve)?, |sum, term| {
                            sum.add_integral(evaluate(term, resolve)?)
                        })
                }
            }
        }
        evaluate(&self.initializer, &resolve)?
            .field_constant(&self.descriptor)
            .and_then(JavaConstant::library_value)
    }
}

/// A qualified field keeps its Java import scope until all source owners are known.
pub(crate) struct SelectedJavaFieldReference {
    target_owner: JavaConstantQualifier,
    pub(crate) name: String,
}

impl SelectedJavaFieldReference {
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
                let initializer = initializer.as_ref()?;
                if matches!(initializer, JavaFieldInitializer::Literal(_)) {
                    return None;
                }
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
                let initializer = self.select_constant_initializer(
                    declaration,
                    type_variables,
                    index,
                    initializer,
                )?;
                Some(JavaSourceConstantLink {
                    owner: declaration.internal.clone(),
                    name: name.clone(),
                    descriptor,
                    initializer,
                })
            })
            .collect()
    }
    fn select_constant_initializer(
        &self,
        declaration: &RawDecl,
        type_variables: &TypeVariables<'_>,
        index: usize,
        initializer: &JavaFieldInitializer,
    ) -> Option<Initializer> {
        Some(match initializer {
            JavaFieldInitializer::Literal(value) => Initializer::Literal(value.clone()),
            JavaFieldInitializer::FieldReference(reference) => Initializer::FieldReference(
                self.select_constant_field(declaration, type_variables, index, reference)?,
            ),
            JavaFieldInitializer::Sum(terms) => Initializer::Sum(
                terms
                    .iter()
                    .map(|term| {
                        self.select_constant_initializer(declaration, type_variables, index, term)
                    })
                    .collect::<Option<_>>()?,
            ),
        })
    }

    fn select_constant_field(
        &self,
        declaration: &RawDecl,
        type_variables: &TypeVariables<'_>,
        index: usize,
        reference: &JavaFieldReference,
    ) -> Option<SelectedJavaFieldReference> {
        let target_owner = match &reference.qualifier {
            None => {
                // A simple name referring to a later field in the same class is an illegal
                // forward reference. Leave inherited and statically imported names to the
                // full Java name resolver rather than guessing their owner.
                declaration.fields[..index]
                    .iter()
                    .any(|(name, ..)| name == &reference.name)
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
                        name: qualifier.clone(),
                    }
                }
            }
        };
        Some(SelectedJavaFieldReference {
            target_owner,
            name: reference.name.clone(),
        })
    }
}
