//! The `Record` attribute of a record class: its components and their own attributes.

use super::{u2, u4, ClassWriter};

/// One component of the `Record` attribute: its `name` and `desc` UTF8 constant indices, an optional
/// generic `Signature`, and the encoded annotations the component itself carries.
pub(super) struct RecordComponentInfo {
    name: u16,
    desc: u16,
    signature: Option<u16>,
    visible_anns: Vec<Vec<u8>>,
    invisible_anns: Vec<Vec<u8>>,
}

impl ClassWriter {
    /// Append a component to the class's `Record` attribute. `visible_anns`/`invisible_anns` are
    /// encoded `annotation` structures for the component's own `RuntimeVisibleAnnotations` and
    /// `RuntimeInvisibleAnnotations`.
    pub fn add_record_component(
        &mut self,
        name: &str,
        desc: &str,
        signature: Option<&str>,
        visible_anns: Vec<Vec<u8>>,
        invisible_anns: Vec<Vec<u8>>,
    ) {
        let name = self.cp.utf8(name);
        let desc = self.cp.utf8(desc);
        let signature = signature.map(|signature| self.cp.utf8(signature));
        self.record_components.push(RecordComponentInfo {
            name,
            desc,
            signature,
            visible_anns,
            invisible_anns,
        });
    }

    /// The encoded `Record` attribute as its name index and body, absent for a class without
    /// components.
    pub(super) fn record_attribute(&mut self) -> Option<(u16, Vec<u8>)> {
        if self.record_components.is_empty() {
            return None;
        }
        let name = self.cp.utf8("Record");
        let signature_name = self.cp.utf8("Signature");
        let rva_name = self.cp.utf8("RuntimeVisibleAnnotations");
        let ria_name = self.cp.utf8("RuntimeInvisibleAnnotations");
        let mut body = Vec::new();
        u2(&mut body, self.record_components.len() as u16);
        for component in &self.record_components {
            u2(&mut body, component.name);
            u2(&mut body, component.desc);
            u2(
                &mut body,
                component.signature.is_some() as u16
                    + !component.visible_anns.is_empty() as u16
                    + !component.invisible_anns.is_empty() as u16,
            );
            if let Some(signature) = component.signature {
                u2(&mut body, signature_name);
                u4(&mut body, 2);
                u2(&mut body, signature);
            }
            for (attribute, annotations) in [
                (rva_name, &component.visible_anns),
                (ria_name, &component.invisible_anns),
            ] {
                if annotations.is_empty() {
                    continue;
                }
                u2(&mut body, attribute);
                u4(
                    &mut body,
                    2 + annotations.iter().map(Vec::len).sum::<usize>() as u32,
                );
                u2(&mut body, annotations.len() as u16);
                for annotation in annotations {
                    body.extend_from_slice(annotation);
                }
            }
        }
        Some((name, body))
    }
}

/// Class attributes in kotlinc's order, with this class's `Record` attribute last. `class_attributes`
/// is prepended; nothing else pushes it. `InnerClasses`, then `EnclosingMethod`, then `Signature`:
/// writing the signature first transposes them on a generic class with a nested member.
pub(super) fn assemble_ordered_attributes(
    writer: &mut ClassWriter,
    inner_classes: Option<(u16, Vec<u8>)>,
    enclosing_method: Option<(u16, Vec<u8>)>,
    signature_name: Option<u16>,
    tail: [Option<(u16, Vec<u8>)>; 7],
    record: Option<(u16, Vec<u8>)>,
) -> Vec<(u16, Vec<u8>)> {
    let mut ordered = std::mem::take(&mut writer.class_attributes);
    ordered.extend(inner_classes);
    ordered.extend(enclosing_method);
    if let Some(signature) = writer.class_signature {
        let mut body = Vec::new();
        u2(&mut body, signature);
        ordered.push((signature_name.unwrap(), body));
    }
    ordered.extend(tail.into_iter().flatten());
    ordered.extend(record);
    ordered
}
