//! `$DefaultImpls` forwarders and the generic signature of a method moved onto that holder.
//!
//! The interface keeps the real body. The holder republishes it as a static method whose first
//! parameter is the interface receiver, and whose signature promotes the interface's type
//! parameters onto the method.

use super::method_defaults::{default_stub_access, default_stub_params};
use super::signature_formatter::{JvmSignatureFormatter, Wildcards};
use super::{emit_return, jvm_type_params, load, slot_words};
use krusty::ir::IrFile;
use krusty::jvm::classfile::{ClassWriter, CodeBuilder};
use krusty::jvm::method_descriptors::jvm_declared_ty;
use krusty::jvm::names::method_descriptor;
use krusty::types::{Ty, TypeName};

/// The compatibility holder shared by moved bodies, property annotation carriers and default stubs.
pub(super) fn holder<'a>(
    holder: &'a mut Option<ClassWriter>,
    interface: &str,
    opts: &super::EmitOptions,
) -> &'a mut ClassWriter {
    holder.get_or_insert_with(|| {
        let mut writer = super::new_writer(
            &format!("{interface}$DefaultImpls"),
            "java/lang/Object",
            opts,
        );
        writer.set_access(0x0011 | 0x0020); // PUBLIC | FINAL | SUPER
        writer
    })
}

/// Move only a recorded property annotation carrier onto a legacy holder. Its static frame
/// belongs to the declaration itself; a moved instance body's synthetic receiver is absent.
pub(super) fn emit_annotation_carrier(
    ir: &IrFile,
    function: u32,
    interface: TypeName,
    facade: &str,
    writer: &mut Option<ClassWriter>,
    env: &super::EmitEnv,
    opts: &super::EmitOptions,
) -> bool {
    if !ir
        .property_annotation_markers
        .values()
        .any(|&marker| marker == function)
    {
        return false;
    }
    let declaration = &ir.functions[function as usize];
    assert!(
        declaration.is_static && declaration.body.is_some(),
        "a property annotation carrier has a static body"
    );
    let owner = interface.render();
    super::emit_method(
        ir,
        function,
        super::MethodSlot {
            static_owner: super::StaticOwner::Class(interface),
            instance: false,
        },
        &format!("{owner}$DefaultImpls"),
        facade,
        holder(writer, &owner, opts),
        env,
    );
    true
}

pub(super) fn emit_default_stub_forward(ir: &IrFile, fid: u32, owner: &str, cw: &mut ClassWriter) {
    let f = &ir.functions[fid as usize];
    let ret = jvm_declared_ty(&f.ret);
    let stub_params = default_stub_params(ir, fid, Ty::obj(owner));
    let desc = method_descriptor(&stub_params, ret);
    let name = format!("{}$default", f.name);
    cw.reserve_method_name(&name);
    cw.reserve_descriptor(&desc);
    let argument_words = stub_params.iter().map(|t| slot_words(*t)).sum::<u16>();
    let mut code = CodeBuilder::new(argument_words);
    let mut slot = 0u16;
    for ty in &stub_params {
        load(*ty, slot, &mut code);
        slot += slot_words(*ty);
    }
    let target = cw.interface_methodref(owner, &name, &desc);
    code.invokestatic(target, argument_words as i32, slot_words(ret) as i32);
    let return_pc = code.bytes.len() as u16;
    emit_return(ret, &mut code);
    code.ensure_locals(argument_words);
    code.link();
    cw.add_method(default_stub_access(ir, fid), &name, &desc, &code);
    // kotlinc calls on the declaration's header line (not an expression body's line) and returns
    // on the line the declaration ends on.
    if let Some(line) = ir.function_position(fid).header_line() {
        let mut lines = vec![(0, line)];
        if let Some(end) = ir
            .function_position(fid)
            .end_line
            .filter(|&end| end != 0 && end != line)
        {
            lines.push((return_pc, end));
        }
        cw.set_method_lines(&name, &desc, &lines);
    }
}

/// A moved interface body keeps the source method's generic signature, but `$DefaultImpls` makes
/// the interface receiver its first static parameter and promotes the interface's type parameters
/// to method type parameters. Transform the already-computed method signature so suspend and other
/// specialized signatures retain their exact tail rather than being reconstructed by ABI shape.
pub(super) fn holder_method_signature(
    formatter: &JvmSignatureFormatter<'_>,
    ir: &IrFile,
    receiver: TypeName,
    method_signature: Option<&str>,
    descriptor: &str,
) -> Option<String> {
    let class_signature = ir.class_signature_name(receiver);
    let class_type_params = class_signature
        .map(|signature| signature.type_params.as_slice())
        .unwrap_or_default();
    if class_type_params.is_empty() && method_signature.is_none() {
        return None;
    }

    fn leading_type_parameters(signature: &str) -> (&str, &str) {
        if !signature.starts_with('<') {
            return ("", signature);
        }
        let mut depth = 0usize;
        for (index, byte) in signature.bytes().enumerate() {
            match byte {
                b'<' => depth += 1,
                b'>' => {
                    depth -= 1;
                    if depth == 0 {
                        return (&signature[1..index], &signature[index + 1..]);
                    }
                }
                _ => {}
            }
        }
        ("", signature)
    }

    let class_declaration = class_signature
        .and_then(|signature| jvm_type_params(formatter, signature))
        .unwrap_or_default();
    let class_declaration = class_declaration
        .strip_prefix('<')
        .and_then(|value| value.strip_suffix('>'))
        .unwrap_or_default();
    let base = method_signature.unwrap_or(descriptor);
    let (method_declaration, method_tail) = leading_type_parameters(base);
    let declaration = if class_declaration.is_empty() && method_declaration.is_empty() {
        String::new()
    } else {
        format!("<{class_declaration}{method_declaration}>")
    };

    let receiver_ty = if class_type_params.is_empty() {
        Ty::obj_name(receiver)
    } else {
        let arguments = class_type_params
            .iter()
            .map(|parameter| {
                let bound = parameter
                    .bounds
                    .first()
                    .map(|(bound, _)| *bound)
                    .unwrap_or_else(|| Ty::obj("kotlin/Any"));
                Ty::ty_param(&parameter.name, bound)
            })
            .collect::<Vec<_>>();
        Ty::obj_args_name(receiver, &arguments)
    };
    let receiver_signature = formatter.method_ty(&receiver_ty, Wildcards::Declared)?;
    let parameters = method_tail.strip_prefix('(')?;
    Some(format!("{declaration}({receiver_signature}{parameters}"))
}
