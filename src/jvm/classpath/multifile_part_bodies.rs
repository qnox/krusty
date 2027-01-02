//! The bodies a multifile facade's functions take from its parts.
//!
//! A facade (`FlowKt`) declares no function of its own: by default each of its methods only
//! forwards to the part that declares the function (`FlowKt__TransformKt`), and under
//! `-Xmultifile-parts-inherit` it has no method at all and extends its parts instead. kotlinc
//! inlines the part's body in both cases. The forwarder names that part itself, so it decides
//! which part's body a facade method has: another part may declare a file-private function with
//! the same JVM name and descriptor.

use super::{descriptor_parts, ClassFacade, Classpath, ExtCandidate};
use crate::jvm::classreader::{ClassInfo, MethodCode};
use crate::jvm::inline::{disassemble, invoked_method};
use crate::types::Visibility;
use crate::types::{type_name, TypeName};

impl Classpath {
    /// Collects static candidates exposed through a multifile facade, its inherited parts, and
    /// any non-private part declarations the facade does not forward directly.
    pub(super) fn build_facade_statics(&self, root: TypeName) -> Vec<ExtCandidate> {
        let mut out = Vec::new();
        let Some(root_ci) = self.find_name(root) else {
            return out;
        };
        let root_public = root_ci.is_public();
        let mut cur = Some(root);
        let mut visited = crate::fx_hash::HashSet::default();
        while let Some(cn) = cur {
            if !visited.insert(cn) {
                break;
            }
            let Some(ci) = self.find_name(cn) else { break };
            let compiler_stdlib = self.compiler_stdlib_owns(cn);
            let mut class_facade = ClassFacade::named(ci.meta.multifile_facade.as_deref());
            for m in &ci.methods {
                if !m.is_static() || m.name.starts_with('<') {
                    continue;
                }
                if !root_public && m.is_public() {
                    continue;
                }
                let Some((_, ret_desc)) = descriptor_parts(&m.descriptor) else {
                    continue;
                };
                let public = root_public && m.is_public();
                out.push(ExtCandidate {
                    // A public inherited static is callable through the public multifile facade. A
                    // non-public inline implementation can only be spliced from the class that actually
                    // declares its bytecode, so retain the current superclass/part as its owner.
                    owner: if public { root } else { cn },
                    name: m.name.clone(),
                    descriptor: m.descriptor.clone(),
                    ret_desc,
                    signature: m.signature.clone(),
                    public,
                    compiler_stdlib,
                    facade: class_facade.of_static(public, type_name),
                });
            }
            cur = ci.super_class;
        }
        self.add_unforwarded_part_statics(root, &root_ci, &mut out);
        out
    }

    /// The public declarations a multifile facade forwards no method to: an `@InlineOnly`
    /// function is a private static of its part alone, spliced from there. A part's file-private
    /// functions are not the facade's, so only a declaration visible outside its file is added.
    fn add_unforwarded_part_statics(
        &self,
        facade: TypeName,
        class: &ClassInfo,
        statics: &mut Vec<ExtCandidate>,
    ) {
        for part in &class.meta.multifile_parts {
            let part = type_name(part);
            let Some(info) = self.find_name(part) else {
                continue;
            };
            let functions = self.meta_functions_name(part);
            for method in &info.methods {
                if !method.is_static()
                    || method.is_public()
                    || method.name.starts_with('<')
                    || statics.iter().any(|existing| {
                        existing.name == method.name && existing.descriptor == method.descriptor
                    })
                    || !functions.iter().any(|function| {
                        function.jvm_name == method.name
                            && function.visibility != Visibility::Private
                            && function
                                .jvm_desc
                                .is_none_or(|descriptor| descriptor == method.descriptor)
                    })
                {
                    continue;
                }
                let Some((_, ret_desc)) = descriptor_parts(&method.descriptor) else {
                    continue;
                };
                statics.push(ExtCandidate {
                    owner: part,
                    name: method.name.clone(),
                    descriptor: method.descriptor.clone(),
                    ret_desc,
                    signature: method.signature.clone(),
                    public: false,
                    compiler_stdlib: self.compiler_stdlib_owns(part),
                    facade: Some(facade),
                });
            }
        }
    }

    /// The body of `internal`'s method `name descriptor`: the part's when `internal` is a facade
    /// that forwards to or extends a part, otherwise its own. `None` when no class in the chain
    /// declares one, or when the part a forwarder names has no readable body.
    pub(super) fn method_code_through_parts(
        &self,
        internal: TypeName,
        name: &str,
        descriptor: &str,
        catalog_complete: bool,
    ) -> Option<MethodCode> {
        let class = self.find_name(super::super::jvm_class_map::to_jvm_type_name(internal));
        let parts = class
            .as_ref()
            .map(|class| class.meta.multifile_parts.as_slice())
            .unwrap_or_default();
        let own = self.own_method_code(internal, name, descriptor, catalog_complete);
        if let Some(own) = own {
            // A forwarder names the implementation: its part's body, or none when that body is
            // unavailable. The forwarder itself is never the function's body.
            return match forwarded_part(&own, name, descriptor, parts) {
                Some(part) => {
                    self.own_method_code(type_name(part), name, descriptor, catalog_complete)
                }
                None => Some(own),
            };
        }
        // A callable `suspend inline` function has no `$$forInline` forwarder on the multifile
        // facade; follow the public facade forwarder of its base method to the part that declares
        // `name`.
        if !parts.is_empty() {
            if let Some(part) = name
                .strip_suffix(super::super::names::FOR_INLINE_SUFFIX)
                .and_then(|base_name| {
                    let forwarder =
                        self.own_method_code(internal, base_name, descriptor, catalog_complete)?;
                    forwarded_part(&forwarder, base_name, descriptor, parts)
                })
            {
                return self.own_method_code(type_name(part), name, descriptor, catalog_complete);
            }
        }
        let mut superclass = class.and_then(|class| class.super_class);
        while let Some(current) = superclass {
            if current == crate::types::wk::java_object() {
                break;
            }
            if let Some(body) = self.own_method_code(current, name, descriptor, catalog_complete) {
                return Some(body);
            }
            superclass = self.find_name(current).and_then(|class| class.super_class);
        }
        None
    }
}

/// The part among `parts` that the facade method `own` forwards `name descriptor` to.
fn forwarded_part<'p>(
    own: &MethodCode,
    name: &str,
    descriptor: &str,
    parts: &'p [String],
) -> Option<&'p str> {
    if parts.is_empty() {
        return None;
    }
    let instructions = disassemble(&own.code)?;
    instructions.iter().find_map(|instruction| {
        let (owner, callee, callee_descriptor, _) = invoked_method(instruction, &own.source_cp)?;
        if callee != name || callee_descriptor != descriptor {
            return None;
        }
        parts
            .iter()
            .find(|part| part.as_str() == owner)
            .map(String::as_str)
    })
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{test_temp_dir, write_test_archive_entries};
    use super::*;
    use crate::jvm::classfile::{
        ClassWriter, CodeBuilder, MetadataStamp, ACC_FINAL, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC,
        ACC_SUPER,
    };

    const META_STAMP: MetadataStamp = MetadataStamp {
        version: [2, 2, 0],
        pre_release: false,
    };

    fn part_class(internal: &str, facade: &str, with_for_inline: Option<i32>) -> Vec<u8> {
        let mut cw = ClassWriter::new(internal, "java/lang/Object");
        cw.set_access(ACC_FINAL | ACC_SUPER);
        let mut base = CodeBuilder::new(0);
        base.push_int(1, &mut cw);
        base.ireturn();
        cw.add_method(ACC_PUBLIC | ACC_STATIC, "consume", "()I", &base);
        if let Some(value) = with_for_inline {
            let mut for_inline = CodeBuilder::new(0);
            for_inline.push_int(value, &mut cw);
            for_inline.ireturn();
            cw.add_method(
                ACC_PRIVATE | ACC_STATIC,
                "consume$$forInline",
                "()I",
                &for_inline,
            );
        }
        cw.set_multifile_part_metadata(META_STAMP, 48, (&[], &[]), facade);
        cw.finish()
    }

    fn facade_class(facade: &str, target_part: &str, parts: &[String]) -> Vec<u8> {
        let mut cw = ClassWriter::new(facade, "java/lang/Object");
        let mut code = CodeBuilder::new(0);
        let methodref = cw.methodref(target_part, "consume", "()I");
        code.invokestatic(methodref, 0, 1);
        code.ireturn();
        cw.add_method(ACC_PUBLIC | ACC_STATIC, "consume", "()I", &code);
        cw.set_multifile_facade_metadata(META_STAMP, 48, parts);
        cw.finish()
    }

    #[test]
    fn for_inline_body_follows_multifile_facade_forwarder_to_declaring_part() {
        let directory = test_temp_dir("multifile-for-inline");
        let jar = directory.join("multi.jar");
        let parts = vec![
            "p/MultiKt__FirstKt".to_string(),
            "p/MultiKt__SecondKt".to_string(),
        ];
        write_test_archive_entries(
            &jar,
            &[
                (
                    "p/MultiKt.class",
                    &facade_class("p/MultiKt", "p/MultiKt__FirstKt", &parts),
                ),
                (
                    "p/MultiKt__FirstKt.class",
                    &part_class("p/MultiKt__FirstKt", "p/MultiKt", Some(11)),
                ),
                (
                    "p/MultiKt__SecondKt.class",
                    &part_class("p/MultiKt__SecondKt", "p/MultiKt", Some(22)),
                ),
            ],
        );

        let classpath = Classpath::new(vec![jar]);
        let body = classpath
            .method_code_name(type_name("p/MultiKt"), "consume$$forInline", "()I")
            .expect("facade forwarder resolves declaring part's $$forInline copy");
        assert_eq!(body.defining_class, "p/MultiKt__FirstKt");
        assert_eq!(body.code, vec![0x10, 11, 0xac]); // bipush 11; ireturn

        drop(classpath);
        std::fs::remove_dir_all(directory).expect("remove temp dir");
    }

    #[test]
    fn for_inline_body_returns_none_when_forwarded_part_lacks_for_inline_copy() {
        let directory = test_temp_dir("multifile-for-inline-missing");
        let jar = directory.join("multi.jar");
        let parts = vec![
            "p/MultiKt__FirstKt".to_string(),
            "p/MultiKt__SecondKt".to_string(),
        ];
        write_test_archive_entries(
            &jar,
            &[
                (
                    "p/MultiKt.class",
                    &facade_class("p/MultiKt", "p/MultiKt__FirstKt", &parts),
                ),
                (
                    "p/MultiKt__FirstKt.class",
                    &part_class("p/MultiKt__FirstKt", "p/MultiKt", None),
                ),
                (
                    "p/MultiKt__SecondKt.class",
                    &part_class("p/MultiKt__SecondKt", "p/MultiKt", Some(22)),
                ),
            ],
        );

        let classpath = Classpath::new(vec![jar]);
        assert!(classpath
            .method_code_name(type_name("p/MultiKt"), "consume$$forInline", "()I")
            .is_none());

        drop(classpath);
        std::fs::remove_dir_all(directory).expect("remove temp dir");
    }
}
