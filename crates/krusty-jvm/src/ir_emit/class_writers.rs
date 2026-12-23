//! The writers of classes that belong to the file's nest: each carries the nest's `InnerClasses`
//! candidates from creation.

use krusty::jvm::classfile::ClassWriter;

use super::{new_writer_generic, EmitEnv, EmitOptions};

/// [`new_writer_generic`] for a class of the file's nest: it carries the nest's `InnerClasses`
/// candidates from creation, and `ClassWriter::finish` keeps the rows its own class file mentions.
pub(super) fn new_registered_writer_generic(
    env: &EmitEnv,
    internal: &str,
    signature: Option<&str>,
    super_internal: &str,
    opts: &EmitOptions,
) -> ClassWriter {
    let mut cw = new_writer_generic(internal, signature, super_internal, opts);
    env.inner_classes.register(&mut cw);
    cw
}

/// [`new_registered_writer_generic`] without a generic `Signature`.
pub(super) fn new_registered_writer(
    env: &EmitEnv,
    internal: &str,
    super_internal: &str,
    opts: &EmitOptions,
) -> ClassWriter {
    new_registered_writer_generic(env, internal, None, super_internal, opts)
}
