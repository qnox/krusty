//! The applied form of each of a class's supertypes, over the class's own type parameters.

use super::JvmLibraries;
use crate::jvm::classreader::ClassInfo;
use crate::jvm::jvm_class_map::type_names_map_to_same_jvm_internal;
use crate::types::{Ty, TypeName, TypeNameList};

impl JvmLibraries {
    /// One template per entry of `supertypes`, in order: the application `declared` states for it,
    /// else the class's own formals for its mapped face, else the bare classifier. A Java class
    /// that names a generic supertype without arguments inherits its members through the raw view,
    /// as for any other raw occurrence.
    pub(super) fn supertype_templates(
        &self,
        class: &ClassInfo,
        (internal_name, type_params): (TypeName, &[String]),
        supertypes: &TypeNameList,
        declared: &[Ty],
    ) -> Vec<Ty> {
        let self_arguments = type_params
            .iter()
            .map(|formal| Ty::ty_param(formal, Ty::obj("kotlin/Any")))
            .collect::<Vec<_>>();
        supertypes
            .iter_ids()
            .map(|semantic| {
                let stated = declared
                    .iter()
                    .map(|template| {
                        crate::libraries::function_classifiers::supertype_classifier(*template)
                    })
                    .find(|template| {
                        template.obj_internal().is_some_and(|declared| {
                            declared == semantic
                                || type_names_map_to_same_jvm_internal(declared, semantic)
                        })
                    });
                let template = match stated {
                    Some(template) => Ty::obj_args_name(semantic, template.type_args()),
                    None if type_names_map_to_same_jvm_internal(internal_name, semantic) => {
                        Ty::obj_args_name(semantic, &self_arguments)
                    }
                    None => Ty::obj_name(semantic),
                };
                if class.meta.is_present() {
                    template
                } else {
                    self.java_raw_occurrences(template)
                }
            })
            .collect()
    }
}
