//! Java source files compiled beside Kotlin sources contribute declaration headers before Kotlin
//! signature resolution. This module installs them as a stub overlay over the classpath.

use super::JvmLibraries;
use crate::fx_hash::{HashMap, HashSet};
use crate::jvm::java_stub::JavaSourceConstantLink;
use crate::libraries::{LibConst, LibraryConst, SourceConstantClassifier, SourceConstantFile};
use crate::types::{Ty, TypeName, Visibility};

type JavaFieldValues = HashMap<(String, String, String), LibConst>;
type KotlinFieldValues<'a> = HashMap<(String, String), Option<&'a LibraryConst>>;

#[derive(Default)]
pub(super) struct SourceConstants {
    pub(super) links: Vec<JavaSourceConstantLink>,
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
        if self.source_headers.borrow().is_some() {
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
        *self.source_headers.borrow_mut() = Some(self.cp.push_stub_overlay(headers.classes));
        self.source_constants.borrow_mut().links = headers.constant_links;
        Ok(())
    }
}

impl JvmLibraries {
    pub(super) fn resolve_java_source_constants(
        &self,
        files: &[SourceConstantFile<'_>],
        classifiers: &[SourceConstantClassifier<'_>],
    ) -> bool {
        let mut kotlin_fields = HashMap::default();
        let mut source_owners = HashSet::default();
        let mut all_file_classes_available = true;
        let layout_annotations = [
            crate::types::type_name("kotlin/jvm/JvmName"),
            crate::types::type_name("kotlin/jvm/JvmPackageName"),
            crate::types::type_name("kotlin/jvm/JvmMultifileClass"),
        ];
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
            source_owners.insert(owner.clone());
            for &(name, visibility, ref value) in &file.properties {
                if visibility == Visibility::Private {
                    continue;
                }
                // A conflicting field has no unique declaration payload. Even a field whose value
                // is not available yet must claim its identity in this round.
                kotlin_fields
                    .entry((owner.clone(), name.to_owned()))
                    .and_modify(|slot| *slot = None)
                    .or_insert(value.as_ref());
            }
        }
        for class in classifiers {
            source_owners.insert(class.owner.jvm_binary_name());
            let owners = match class.companion_of {
                Some((outer, interface)) => [Some(outer), interface.then_some(class.owner)],
                None => [Some(class.owner), None],
            };
            for owner in owners.into_iter().flatten().map(TypeName::jvm_binary_name) {
                for &(name, visibility, value) in &class.properties {
                    if visibility != Visibility::Private {
                        kotlin_fields
                            .entry((owner.clone(), name.to_owned()))
                            .and_modify(|slot| *slot = None)
                            .or_insert(value);
                    }
                }
            }
        }
        let mut state = self.source_constants.borrow_mut();
        let mut links = std::mem::take(&mut state.links);
        let mut published_fields = HashSet::default();
        loop {
            let successes = links.len();
            links.retain(|link| {
                let Some(value) = self.java_initializer_value(
                    link,
                    &source_owners,
                    &kotlin_fields,
                    &state.values,
                    all_file_classes_available,
                ) else {
                    return true;
                };
                published_fields.insert(link.name.clone());
                state.values.insert(
                    (
                        link.owner.clone(),
                        link.name.clone(),
                        link.descriptor.clone(),
                    ),
                    value,
                );
                false
            });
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
        source_owners: &HashSet<String>,
        kotlin_fields: &KotlinFieldValues<'_>,
        values: &JavaFieldValues,
        all_file_classes_available: bool,
    ) -> Option<LibConst> {
        link.evaluate(|reference| {
            let owner = reference.resolve_target(
                &|candidate| source_owners.contains(candidate) || self.cp.class_exists(candidate),
                all_file_classes_available,
            )?;
            if source_owners.contains(&owner) {
                return (*kotlin_fields.get(&(owner, reference.name.clone()))?).cloned();
            }
            let class = self.cp.find(&owner)?;
            let mut fields = class
                .fields
                .iter()
                .filter(|field| field.name == reference.name);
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
            let value = values
                .get(&(
                    owner.clone(),
                    reference.name.clone(),
                    field.descriptor.clone(),
                ))
                .cloned()
                .or_else(|| field.const_value.as_ref().map(Self::library_const))?;
            Some(LibraryConst {
                ty: constant_type(&field.descriptor)?,
                value,
            })
        })
    }

    pub(super) fn source_field_constant(
        &self,
        owner: TypeName,
        name: &str,
        descriptor: &str,
        ty: Ty,
    ) -> Option<LibraryConst> {
        let state = self.source_constants.borrow();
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
