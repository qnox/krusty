//! Java source files compiled beside Kotlin sources contribute declaration headers before Kotlin
//! signature resolution. This module installs them as a stub overlay over the classpath.

use super::JvmLibraries;
use crate::fx_hash::{HashMap, HashSet};
use crate::jvm::java_stub::{JavaConstantReference, JavaSourceConstantLink};
use crate::libraries::{LibConst, LibraryConst, SourceConstantClass, SourceConstantFile};
use crate::types::{Ty, TypeName, Visibility};

type JavaFieldValues = HashMap<(String, String, String), LibConst>;
type FacadeFieldValues<'a> = HashMap<(String, String), Option<&'a LibraryConst>>;

struct SourceConstantContext<'a> {
    facades: &'a HashSet<String>,
    source_classifiers: &'a HashSet<String>,
    facade_fields: &'a FacadeFieldValues<'a>,
    values: &'a JavaFieldValues,
    all_file_classes_available: bool,
}

#[derive(Default)]
pub(super) struct SourceModuleHeaders {
    /// Owns the normalized Java headers and restores any outer overlay when the provider drops.
    overlay: Option<crate::jvm::classpath::StubOverlayGuard>,
    pub(super) links: Vec<JavaSourceConstantLink>,
    source_classifiers: HashSet<String>,
    values: JavaFieldValues,
}

impl JvmLibraries {
    pub(super) fn install_java_source_headers(
        &self,
        sources: &[crate::libraries::PlatformSourceHeaderInput<'_>],
        source_classifiers: &[(TypeName, crate::types::Visibility)],
    ) -> Result<(), crate::libraries::SourceHeaderError> {
        let java = sources
            .iter()
            .map(|source| {
                (
                    source.source,
                    source.file_stem.map_or_else(
                        || format!("Source{}.java", source.source),
                        |stem| format!("{stem}.java"),
                    ),
                    source.text.to_string(),
                )
            })
            .collect::<Vec<_>>();
        if java.is_empty() {
            return Ok(());
        }
        if self.source_headers.borrow().overlay.is_some() {
            return Err(crate::libraries::SourceHeaderError {
                source: java[0].0,
                message: "JVM source-module headers were installed more than once".into(),
            });
        }
        let source_classifiers = source_classifiers
            .iter()
            .copied()
            .collect::<crate::fx_hash::HashMap<_, _>>();
        let world = crate::jvm::java_stub::SourceModuleHeaderWorld {
            source_classifiers: &source_classifiers,
            classpath: &self.cp,
        };
        let java_blocks = java
            .iter()
            .map(|(_, name, source)| (name.clone(), source.clone()))
            .collect::<Vec<_>>();
        // Lenient, like kotlinc: one unresolvable Java type must not withdraw every Java header of
        // the module (`an_unresolved_type_in_one_java_source_keeps_the_module_java_headers`).
        let headers = crate::jvm::java_stub::stub_classes_with_constants(
            &java_blocks,
            crate::jvm::java_stub::StubMode::Lenient,
            &world,
        )
        .expect("lenient Java header stubbing keeps every source set");
        let mut state = self.source_headers.borrow_mut();
        state.overlay = Some(self.cp.push_stub_overlay(headers.classes));
        state.links = headers.constant_links;
        state.source_classifiers = source_classifiers
            .keys()
            .map(|name| name.jvm_binary_name())
            .collect();
        Ok(())
    }
}

impl JvmLibraries {
    pub(super) fn resolve_java_source_constants(
        &self,
        files: &[SourceConstantFile<'_>],
        classes: &[SourceConstantClass<'_>],
    ) -> bool {
        let mut facade_fields = HashMap::default();
        let mut facades = HashSet::default();
        let mut all_file_classes_available = true;
        let layout_annotations = crate::jvm::names::file_class_layout_annotations();
        for file in files {
            if file
                .pending_annotations
                .iter()
                .any(|annotation| layout_annotations.contains(annotation))
            {
                all_file_classes_available = false;
                continue;
            }
            let (part, facade, package) =
                crate::jvm::names::checked_file_class_layout(file.file_stem, &file.annotations);
            let name = facade.as_deref().unwrap_or(&part);
            let owner = match package.as_deref().or(file.package) {
                Some(package) if !package.is_empty() => {
                    format!("{}/{name}", package.replace('.', "/"))
                }
                _ => name.to_owned(),
            };
            facades.insert(owner.clone());
            for &(name, visibility, ref value) in &file.properties {
                if visibility == Visibility::Private {
                    continue;
                }
                // A conflicting field has no unique declaration payload. Even a field whose value
                // is not available yet must claim its identity in this round.
                facade_fields
                    .entry((owner.clone(), name.to_owned()))
                    .and_modify(|slot| *slot = None)
                    .or_insert(value.as_ref());
            }
        }
        // A singleton's `const val` is a static field of the singleton, and a companion's is a
        // static field of the classifier that owns the companion (kotlinc's JVM lowering).
        for class in classes {
            let owner = class
                .companion_of
                .unwrap_or(class.singleton)
                .jvm_binary_name();
            facades.insert(owner.clone());
            for &(name, visibility, ref value) in &class.properties {
                if visibility == Visibility::Private {
                    continue;
                }
                facade_fields
                    .entry((owner.clone(), name.to_owned()))
                    .and_modify(|slot| *slot = None)
                    .or_insert(value.as_ref());
            }
        }
        let mut state = self.source_headers.borrow_mut();
        let mut links = std::mem::take(&mut state.links);
        let mut published_fields = HashSet::default();
        loop {
            let successes = links.len();
            let (source_classifiers, values) = (&state.source_classifiers, &mut state.values);
            let mut newly_published = Vec::new();
            links.retain(|link| {
                let context = SourceConstantContext {
                    facades: &facades,
                    source_classifiers,
                    facade_fields: &facade_fields,
                    values,
                    all_file_classes_available,
                };
                let Some(value) = self.java_initializer_value(link, &context) else {
                    return true;
                };
                published_fields.insert(link.name.clone());
                newly_published.push((
                    (
                        link.owner.clone(),
                        link.name.clone(),
                        link.descriptor.clone(),
                    ),
                    value,
                ));
                false
            });
            for (key, value) in newly_published {
                values.insert(key, value);
            }
            if successes == links.len() {
                break;
            }
        }
        state.links = links;
        if published_fields.is_empty() {
            return false;
        }
        self.cp
            .invalidate_source_constant_symbols(&published_fields);
        true
    }

    fn java_initializer_value(
        &self,
        link: &JavaSourceConstantLink,
        context: &SourceConstantContext<'_>,
    ) -> Option<LibConst> {
        link.evaluate(&mut |reference| self.referenced_constant(link, reference, context))
    }

    /// The constant a field read by the initializer of `link` holds, once its declaration is
    /// proved a visible `static final` field with a published value.
    fn referenced_constant(
        &self,
        link: &JavaSourceConstantLink,
        reference: &JavaConstantReference,
        context: &SourceConstantContext<'_>,
    ) -> Option<LibraryConst> {
        let owner = reference.resolve_target(
            &|candidate| {
                context.facades.contains(candidate)
                    || context.source_classifiers.contains(candidate)
                    || self.cp.class_exists(candidate)
            },
            context.all_file_classes_available,
        )?;
        if context.facades.contains(&owner) {
            (*context
                .facade_fields
                .get(&(owner, reference.target.clone()))?)
            .cloned()
        } else if context.source_classifiers.contains(&owner) {
            None
        } else {
            let class = self.cp.find(&owner)?;
            let mut fields = class
                .fields
                .iter()
                .filter(|field| field.name == reference.target);
            let field = fields.next()?;
            use crate::jvm::classfile::{ACC_FINAL, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC};
            if fields.next().is_some()
                || field.access & (ACC_STATIC | ACC_FINAL) != (ACC_STATIC | ACC_FINAL)
                || (owner != link.owner
                    && field.access & ACC_PUBLIC == 0
                    && (field.access & ACC_PRIVATE != 0
                        || owner.rsplit_once('/').map(|(package, _)| package)
                            != link.owner.rsplit_once('/').map(|(package, _)| package)))
            {
                return None;
            }
            let value = context
                .values
                .get(&(
                    owner.clone(),
                    reference.target.clone(),
                    field.descriptor.clone(),
                ))
                .cloned()
                .or_else(|| field.const_value.as_ref().map(Self::library_const))?;
            Some(LibraryConst {
                ty: constant_type(&field.descriptor)?,
                value,
            })
        }
    }

    pub(super) fn source_field_constant(
        &self,
        owner: TypeName,
        name: &str,
        descriptor: &str,
        ty: Ty,
    ) -> Option<LibraryConst> {
        let state = self.source_headers.borrow();
        if state.values.is_empty() {
            return None;
        }
        let key = (
            owner.jvm_binary_name(),
            name.to_owned(),
            descriptor.to_owned(),
        );
        Some(LibraryConst {
            ty,
            value: state.values.get(&key)?.clone(),
        })
    }
}

fn constant_type(descriptor: &str) -> Option<Ty> {
    Some(match descriptor {
        "Z" => Ty::Boolean,
        "B" => Ty::Byte,
        "S" => Ty::Short,
        "C" => Ty::Char,
        "I" => Ty::Int,
        "J" => Ty::Long,
        "F" => Ty::Float,
        "D" => Ty::Double,
        "Ljava/lang/String;" => Ty::String,
        _ => return None,
    })
}
