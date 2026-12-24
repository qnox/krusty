//! Java classfile ABI filtering for Bazel worker `--abi-out` jars.
//!
//! Matches `intellij-community`'s `JavaAbiClassFilter` (`IJAR_COMPLIANT` mode): removes private
//! fields and methods, `<clinit>`, synthetic non-bridge methods, method `Code` attributes,
//! `BootstrapMethods`, and local or anonymous classes (along with their `InnerClasses` and
//! `NestMembers` references). Constant pool indices in kept structures remain unchanged so kept
//! member attributes (`Signature`, annotations, and type annotations) stay byte-for-byte valid,
//! while `CONSTANT_Dynamic` (tag 17) and `CONSTANT_InvokeDynamic` (tag 18) entries are neutralized
//! in place as `CONSTANT_Integer(0)` so JVMS §4.7.23 holds after `BootstrapMethods` removal.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

const CLASS_MAGIC: u32 = 0xCAFE_BABE;
const CONSTANT_INTEGER: u8 = 3;
const ACC_PRIVATE: u16 = 0x0002;
const ACC_BRIDGE: u16 = 0x0040;
const ACC_SYNTHETIC: u16 = 0x1000;

/// Filter a compiled Java `.class` file to its compile-time ABI surface.
///
/// Returns `Ok(None)` when the class itself is local, anonymous, or enclosed by one, and should be
/// omitted from the ABI jar.
pub fn filter_class(bytes: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let mut reader = ClassBytes::new(bytes);
    let magic = reader.read_u32()?;
    if magic != CLASS_MAGIC {
        return Err(format!("invalid classfile magic 0x{magic:08x}"));
    }
    let _minor = reader.read_u16()?;
    let _major = reader.read_u16()?;

    let cp = parse_constant_pool(&mut reader)?;
    let _access_flags = reader.read_u16()?;
    let this_class = reader.read_u16()?;
    let _super_class = reader.read_u16()?;
    let interfaces_count = usize::from(reader.read_u16()?);
    reader.skip(interfaces_count * 2)?;
    let header_end = reader.offset;

    let kept_fields = parse_kept_fields(&mut reader)?;
    let kept_methods = parse_kept_methods(&mut reader, &cp)?;
    let class_attrs = parse_attributes(&mut reader)?;
    if reader.offset != bytes.len() {
        return Err(format!(
            "classfile has {} trailing byte(s)",
            bytes.len() - reader.offset
        ));
    }

    if class_attrs
        .iter()
        .any(|attr| cp.utf8(attr.name_index) == Some(b"EnclosingMethod"))
    {
        return Ok(None);
    }

    let inner_classes = parse_inner_classes(&class_attrs, &cp)?;
    if let Some(this_name) = cp.class_name(this_class) {
        if inner_classes.contains_key(this_name) && !is_nameable(&inner_classes, this_name) {
            return Ok(None);
        }
    }

    let kept_class_attrs = filter_class_attributes(&class_attrs, &cp, &inner_classes)?;

    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[..header_end]);
    for offset in cp.dynamic_entry_offsets {
        // JVMS §4.7.23 requires BootstrapMethods whenever CONSTANT_Dynamic (17) or
        // CONSTANT_InvokeDynamic (18) appears in the constant pool. Both are 5-byte single-slot
        // entries referenced only by Code and BootstrapMethods (both stripped), so overwriting
        // them with CONSTANT_Integer(0) keeps all constant-pool indices intact.
        out[offset..offset + 5].copy_from_slice(&[CONSTANT_INTEGER, 0, 0, 0, 0]);
    }
    push_u16(&mut out, u16_len(kept_fields.len(), "fields")?);
    for field in kept_fields {
        out.extend_from_slice(field);
    }
    push_u16(&mut out, u16_len(kept_methods.len(), "methods")?);
    for method in kept_methods {
        out.extend_from_slice(&method);
    }
    push_u16(&mut out, u16_len(kept_class_attrs.len(), "attributes")?);
    for attr in kept_class_attrs {
        out.extend_from_slice(&attr);
    }
    Ok(Some(out))
}

/// Write `abi_jar` from `output_jar`, filtering `.class` entries compiled from Java sources.
pub fn write_abi_jar(
    output_jar: &Path,
    abi_jar: &Path,
    java_entries: &[String],
) -> Result<(), String> {
    if java_entries.is_empty() {
        std::fs::copy(output_jar, abi_jar).map_err(|error| {
            format!(
                "cannot copy {} to {}: {error}",
                output_jar.display(),
                abi_jar.display()
            )
        })?;
        return Ok(());
    }

    let java_set: HashSet<&str> = java_entries.iter().map(String::as_str).collect();
    let input_file = std::fs::File::open(output_jar)
        .map_err(|error| format!("cannot open {}: {error}", output_jar.display()))?;
    let mut archive = krusty::archive::open_file(input_file)
        .map_err(|error| format!("cannot read {}: {error}", output_jar.display()))?;

    let output_file = std::fs::File::create(abi_jar)
        .map_err(|error| format!("cannot create {}: {error}", abi_jar.display()))?;
    let mut writer = ZipWriter::new(output_file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("cannot read {}: {error}", output_jar.display()))?;
        let name = entry
            .name()
            .map_err(|error| {
                format!(
                    "cannot read entry name in {}: {error}",
                    output_jar.display()
                )
            })?
            .into_owned();
        if entry.is_dir() {
            writer
                .add_directory(name, options)
                .map_err(|error| format!("cannot write {}: {error}", abi_jar.display()))?;
            continue;
        }
        let mut content = Vec::with_capacity(entry.size() as usize);
        entry
            .read_to_end(&mut content)
            .map_err(|error| format!("cannot read entry {name}: {error}"))?;

        let filtered = if java_set.contains(name.as_str()) && name.ends_with(".class") {
            match filter_class(&content)
                .map_err(|error| format!("cannot filter {name} for ABI jar: {error}"))?
            {
                Some(bytes) => bytes,
                None => continue,
            }
        } else {
            content
        };
        writer
            .start_file(&name, options)
            .map_err(|error| format!("cannot add {name} to {}: {error}", abi_jar.display()))?;
        writer
            .write_all(&filtered)
            .map_err(|error| format!("cannot write {name} to {}: {error}", abi_jar.display()))?;
    }
    writer
        .finish()
        .map_err(|error| format!("cannot finish {}: {error}", abi_jar.display()))?;
    Ok(())
}

struct ClassBytes<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ClassBytes<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self
            .offset
            .checked_add(len)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| "unexpected end of classfile".to_string())?;
        let slice = &self.bytes[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    fn skip(&mut self, len: usize) -> Result<(), String> {
        self.take(len).map(|_| ())
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let slice = self.take(2)?;
        Ok(u16::from_be_bytes([slice[0], slice[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let slice = self.take(4)?;
        Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }
}

struct ConstantPool<'a> {
    utf8: Vec<Option<&'a [u8]>>,
    classes: Vec<Option<u16>>,
    dynamic_entry_offsets: Vec<usize>,
}

impl<'a> ConstantPool<'a> {
    fn utf8(&self, index: u16) -> Option<&'a [u8]> {
        self.utf8.get(usize::from(index)).copied().flatten()
    }

    fn class_name(&self, class_index: u16) -> Option<&'a [u8]> {
        let name_index = self
            .classes
            .get(usize::from(class_index))
            .copied()
            .flatten()?;
        self.utf8(name_index)
    }
}

fn parse_constant_pool<'a>(reader: &mut ClassBytes<'a>) -> Result<ConstantPool<'a>, String> {
    let cp_count = usize::from(reader.read_u16()?);
    if cp_count == 0 {
        return Err("classfile constant_pool_count is 0".to_string());
    }
    let mut utf8 = vec![None; cp_count];
    let mut classes = vec![None; cp_count];
    let mut dynamic_entry_offsets = Vec::new();
    let mut index = 1usize;
    while index < cp_count {
        let entry_start = reader.offset;
        let tag = reader.read_u8()?;
        match tag {
            1 => {
                let len = usize::from(reader.read_u16()?);
                utf8[index] = Some(reader.take(len)?);
            }
            3 | 4 | 9 | 10 | 11 | 12 => reader.skip(4)?,
            17 | 18 => {
                reader.skip(4)?;
                dynamic_entry_offsets.push(entry_start);
            }
            5 | 6 => {
                reader.skip(8)?;
                index += 1;
            }
            7 => classes[index] = Some(reader.read_u16()?),
            8 | 16 | 19 | 20 => reader.skip(2)?,
            15 => reader.skip(3)?,
            _ => return Err(format!("unsupported constant pool tag {tag}")),
        }
        index += 1;
    }
    Ok(ConstantPool {
        utf8,
        classes,
        dynamic_entry_offsets,
    })
}

struct RawAttribute<'a> {
    name_index: u16,
    payload: &'a [u8],
    raw: &'a [u8],
}

fn parse_attributes<'a>(reader: &mut ClassBytes<'a>) -> Result<Vec<RawAttribute<'a>>, String> {
    let count = usize::from(reader.read_u16()?);
    let mut attrs = Vec::with_capacity(count);
    for _ in 0..count {
        let start = reader.offset;
        let name_index = reader.read_u16()?;
        let length = usize::try_from(reader.read_u32()?)
            .map_err(|_| "attribute length exceeds usize".to_string())?;
        let payload = reader.take(length)?;
        attrs.push(RawAttribute {
            name_index,
            payload,
            raw: &reader.bytes[start..reader.offset],
        });
    }
    Ok(attrs)
}

fn parse_kept_fields<'a>(reader: &mut ClassBytes<'a>) -> Result<Vec<&'a [u8]>, String> {
    let count = usize::from(reader.read_u16()?);
    let mut kept = Vec::new();
    for _ in 0..count {
        let start = reader.offset;
        let access = reader.read_u16()?;
        let _name = reader.read_u16()?;
        let _desc = reader.read_u16()?;
        let _attrs = parse_attributes(reader)?;
        if access & ACC_PRIVATE == 0 {
            kept.push(&reader.bytes[start..reader.offset]);
        }
    }
    Ok(kept)
}

fn parse_kept_methods(
    reader: &mut ClassBytes<'_>,
    cp: &ConstantPool<'_>,
) -> Result<Vec<Vec<u8>>, String> {
    let count = usize::from(reader.read_u16()?);
    let mut kept = Vec::new();
    for _ in 0..count {
        let access = reader.read_u16()?;
        let name_index = reader.read_u16()?;
        let desc_index = reader.read_u16()?;
        let attrs = parse_attributes(reader)?;
        let is_clinit = cp.utf8(name_index) == Some(b"<clinit>");
        let is_private = access & ACC_PRIVATE != 0;
        let is_non_bridge_synthetic = (access & ACC_SYNTHETIC != 0) && (access & ACC_BRIDGE == 0);
        if is_clinit || is_private || is_non_bridge_synthetic {
            continue;
        }
        let retained_attrs: Vec<&RawAttribute<'_>> = attrs
            .iter()
            .filter(|attr| cp.utf8(attr.name_index) != Some(b"Code"))
            .collect();
        let mut method = Vec::new();
        push_u16(&mut method, access);
        push_u16(&mut method, name_index);
        push_u16(&mut method, desc_index);
        push_u16(
            &mut method,
            u16_len(retained_attrs.len(), "method attributes")?,
        );
        for attr in retained_attrs {
            method.extend_from_slice(attr.raw);
        }
        kept.push(method);
    }
    Ok(kept)
}

struct InnerEntry<'a> {
    outer_name: Option<&'a [u8]>,
    outer_index: u16,
    inner_name_index: u16,
}

fn parse_inner_classes<'a>(
    attrs: &[RawAttribute<'a>],
    cp: &ConstantPool<'a>,
) -> Result<HashMap<&'a [u8], InnerEntry<'a>>, String> {
    let mut map = HashMap::new();
    for attr in attrs {
        if cp.utf8(attr.name_index) != Some(b"InnerClasses") {
            continue;
        }
        let mut payload = ClassBytes::new(attr.payload);
        let count = usize::from(payload.read_u16()?);
        if payload.bytes.len() != 2 + count * 8 {
            return Err("malformed InnerClasses attribute".to_string());
        }
        for _ in 0..count {
            let inner_info = payload.read_u16()?;
            let outer_info = payload.read_u16()?;
            let inner_name_index = payload.read_u16()?;
            let _inner_access = payload.read_u16()?;
            if let Some(inner_name) = cp.class_name(inner_info) {
                map.insert(
                    inner_name,
                    InnerEntry {
                        outer_name: (outer_info != 0)
                            .then(|| cp.class_name(outer_info))
                            .flatten(),
                        outer_index: outer_info,
                        inner_name_index,
                    },
                );
            }
        }
    }
    Ok(map)
}

fn is_nameable(inner_classes: &HashMap<&[u8], InnerEntry<'_>>, class_name: &[u8]) -> bool {
    let mut current = Some(class_name);
    for _ in 0..=inner_classes.len() {
        let Some(name) = current else {
            return true;
        };
        let Some(entry) = inner_classes.get(name) else {
            return true;
        };
        // JVMS §4.7.6: anonymous classes have inner_name_index == 0; local classes have
        // outer_class_info_index == 0. Anything nested inside either cannot be named from source.
        if entry.inner_name_index == 0 || entry.outer_index == 0 {
            return false;
        }
        current = entry.outer_name;
    }
    false
}

fn filter_class_attributes(
    attrs: &[RawAttribute<'_>],
    cp: &ConstantPool<'_>,
    inner_classes: &HashMap<&[u8], InnerEntry<'_>>,
) -> Result<Vec<Vec<u8>>, String> {
    let mut kept = Vec::new();
    for attr in attrs {
        match cp.utf8(attr.name_index) {
            Some(b"BootstrapMethods") => continue,
            Some(b"InnerClasses") => {
                if let Some(encoded) = filter_inner_classes_attr(attr, cp, inner_classes)? {
                    kept.push(encoded);
                }
            }
            Some(b"NestMembers") => {
                if let Some(encoded) = filter_nest_members_attr(attr, cp, inner_classes)? {
                    kept.push(encoded);
                }
            }
            _ => kept.push(attr.raw.to_vec()),
        }
    }
    Ok(kept)
}

fn filter_inner_classes_attr(
    attr: &RawAttribute<'_>,
    cp: &ConstantPool<'_>,
    inner_classes: &HashMap<&[u8], InnerEntry<'_>>,
) -> Result<Option<Vec<u8>>, String> {
    let mut payload = ClassBytes::new(attr.payload);
    let count = usize::from(payload.read_u16()?);
    let mut entries = Vec::new();
    for _ in 0..count {
        let raw = payload.take(8)?;
        let inner_info = u16::from_be_bytes([raw[0], raw[1]]);
        let keep = cp
            .class_name(inner_info)
            .is_none_or(|name| is_nameable(inner_classes, name));
        if keep {
            entries.push(raw);
        }
    }
    if entries.is_empty() {
        return Ok(None);
    }
    let body_len = 2 + entries.len() * 8;
    let mut out = Vec::with_capacity(6 + body_len);
    push_u16(&mut out, attr.name_index);
    push_u32(
        &mut out,
        u32::try_from(body_len).map_err(|_| "InnerClasses length overflows u32".to_string())?,
    );
    push_u16(&mut out, u16_len(entries.len(), "InnerClasses entries")?);
    for entry in entries {
        out.extend_from_slice(entry);
    }
    Ok(Some(out))
}

fn filter_nest_members_attr(
    attr: &RawAttribute<'_>,
    cp: &ConstantPool<'_>,
    inner_classes: &HashMap<&[u8], InnerEntry<'_>>,
) -> Result<Option<Vec<u8>>, String> {
    let mut payload = ClassBytes::new(attr.payload);
    let count = usize::from(payload.read_u16()?);
    if payload.bytes.len() != 2 + count * 2 {
        return Err("malformed NestMembers attribute".to_string());
    }
    let mut members = Vec::new();
    for _ in 0..count {
        let member = payload.read_u16()?;
        let keep = cp
            .class_name(member)
            .is_none_or(|name| is_nameable(inner_classes, name));
        if keep {
            members.push(member);
        }
    }
    if members.is_empty() {
        return Ok(None);
    }
    let body_len = 2 + members.len() * 2;
    let mut out = Vec::with_capacity(6 + body_len);
    push_u16(&mut out, attr.name_index);
    push_u32(
        &mut out,
        u32::try_from(body_len).map_err(|_| "NestMembers length overflows u32".to_string())?,
    );
    push_u16(&mut out, u16_len(members.len(), "NestMembers entries")?);
    for member in members {
        push_u16(&mut out, member);
    }
    Ok(Some(out))
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn u16_len(len: usize, kind: &str) -> Result<u16, String> {
    u16::try_from(len).map_err(|_| format!("{kind} count {len} exceeds u16"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestClassBuilder {
        cp: Vec<u8>,
        cp_count: u16,
    }

    type MethodSpec = (u16, u16, u16, Vec<(u16, Vec<u8>)>);

    impl TestClassBuilder {
        fn new() -> Self {
            Self {
                cp: Vec::new(),
                cp_count: 1,
            }
        }

        fn utf8(&mut self, text: &str) -> u16 {
            let index = self.cp_count;
            self.cp_count += 1;
            self.cp.push(1);
            push_u16(&mut self.cp, text.len() as u16);
            self.cp.extend_from_slice(text.as_bytes());
            index
        }

        fn class(&mut self, internal: &str) -> u16 {
            let name = self.utf8(internal);
            let index = self.cp_count;
            self.cp_count += 1;
            self.cp.push(7);
            push_u16(&mut self.cp, name);
            index
        }

        fn name_and_type(&mut self, name: u16, desc: u16) -> u16 {
            let index = self.cp_count;
            self.cp_count += 1;
            self.cp.push(12);
            push_u16(&mut self.cp, name);
            push_u16(&mut self.cp, desc);
            index
        }

        fn dynamic(&mut self, bsm_index: u16, nat: u16) -> u16 {
            let index = self.cp_count;
            self.cp_count += 1;
            self.cp.push(17);
            push_u16(&mut self.cp, bsm_index);
            push_u16(&mut self.cp, nat);
            index
        }

        fn invoke_dynamic(&mut self, bsm_index: u16, nat: u16) -> u16 {
            let index = self.cp_count;
            self.cp_count += 1;
            self.cp.push(18);
            push_u16(&mut self.cp, bsm_index);
            push_u16(&mut self.cp, nat);
            index
        }

        fn finish(
            &self,
            this_class: u16,
            super_class: u16,
            fields: &[(u16, u16, u16)],
            methods: &[MethodSpec],
            attrs: &[(u16, Vec<u8>)],
        ) -> Vec<u8> {
            let mut out = Vec::new();
            push_u32(&mut out, CLASS_MAGIC);
            push_u16(&mut out, 0);
            push_u16(&mut out, 65);
            push_u16(&mut out, self.cp_count);
            out.extend_from_slice(&self.cp);
            push_u16(&mut out, 0x0021); // ACC_PUBLIC | ACC_SUPER
            push_u16(&mut out, this_class);
            push_u16(&mut out, super_class);
            push_u16(&mut out, 0); // interfaces
            push_u16(&mut out, fields.len() as u16);
            for &(access, name, desc) in fields {
                push_u16(&mut out, access);
                push_u16(&mut out, name);
                push_u16(&mut out, desc);
                push_u16(&mut out, 0);
            }
            push_u16(&mut out, methods.len() as u16);
            for (access, name, desc, mattrs) in methods {
                push_u16(&mut out, *access);
                push_u16(&mut out, *name);
                push_u16(&mut out, *desc);
                push_u16(&mut out, mattrs.len() as u16);
                for (aname, payload) in mattrs {
                    push_u16(&mut out, *aname);
                    push_u32(&mut out, payload.len() as u32);
                    out.extend_from_slice(payload);
                }
            }
            push_u16(&mut out, attrs.len() as u16);
            for (aname, payload) in attrs {
                push_u16(&mut out, *aname);
                push_u32(&mut out, payload.len() as u32);
                out.extend_from_slice(payload);
            }
            out
        }
    }

    struct AbiSummary {
        fields: Vec<Vec<u8>>,
        methods: Vec<Vec<u8>>,
        attrs: Vec<Vec<u8>>,
    }

    fn abi_summary(bytes: &[u8]) -> AbiSummary {
        let mut reader = ClassBytes::new(bytes);
        assert_eq!(reader.read_u32().unwrap(), CLASS_MAGIC);
        reader.read_u16().unwrap();
        reader.read_u16().unwrap();
        let cp = parse_constant_pool(&mut reader).unwrap();
        assert!(
            cp.dynamic_entry_offsets.is_empty(),
            "ABI class must not retain Dynamic or InvokeDynamic constant-pool entries"
        );
        reader.skip(6).unwrap();
        let ifaces = usize::from(reader.read_u16().unwrap());
        reader.skip(ifaces * 2).unwrap();

        let fcnt = usize::from(reader.read_u16().unwrap());
        let mut fields = Vec::new();
        for _ in 0..fcnt {
            reader.read_u16().unwrap();
            let name = reader.read_u16().unwrap();
            reader.read_u16().unwrap();
            parse_attributes(&mut reader).unwrap();
            fields.push(cp.utf8(name).unwrap().to_vec());
        }

        let mcnt = usize::from(reader.read_u16().unwrap());
        let mut methods = Vec::new();
        for _ in 0..mcnt {
            reader.read_u16().unwrap();
            let name = reader.read_u16().unwrap();
            reader.read_u16().unwrap();
            let attrs = parse_attributes(&mut reader).unwrap();
            assert!(
                attrs.iter().all(|a| cp.utf8(a.name_index) != Some(b"Code")),
                "ABI method must not retain Code attribute"
            );
            methods.push(cp.utf8(name).unwrap().to_vec());
        }

        let attrs = parse_attributes(&mut reader)
            .unwrap()
            .into_iter()
            .map(|a| cp.utf8(a.name_index).unwrap().to_vec())
            .collect();
        assert_eq!(reader.offset, bytes.len());
        AbiSummary {
            fields,
            methods,
            attrs,
        }
    }

    #[test]
    fn strips_private_synthetic_code_and_anonymous_nest_entries() {
        let mut b = TestClassBuilder::new();
        let outer = b.class("p/Outer");
        let anon = b.class("p/Outer$1");
        let named_nested = b.class("p/Outer$Nested");
        let obj = b.class("java/lang/Object");
        let priv_f = b.utf8("secret");
        let pub_f = b.utf8("visible");
        let int_desc = b.utf8("I");
        let clinit = b.utf8("<clinit>");
        let priv_m = b.utf8("adaptStrategy");
        let synth_m = b.utf8("lambda$0");
        let bridge_m = b.utf8("bridge");
        let pub_m = b.utf8("use");
        let void_desc = b.utf8("()V");
        let code_attr = b.utf8("Code");
        let sig_attr = b.utf8("Signature");
        let bsm_attr = b.utf8("BootstrapMethods");
        let inner_attr = b.utf8("InnerClasses");
        let nest_attr = b.utf8("NestMembers");
        let nested_simple = b.utf8("Nested");

        let mut inner_payload = Vec::new();
        push_u16(&mut inner_payload, 2);
        // Outer$1: anonymous
        push_u16(&mut inner_payload, anon);
        push_u16(&mut inner_payload, 0);
        push_u16(&mut inner_payload, 0);
        push_u16(&mut inner_payload, 0);
        // Outer$Nested: named
        push_u16(&mut inner_payload, named_nested);
        push_u16(&mut inner_payload, outer);
        push_u16(&mut inner_payload, nested_simple);
        push_u16(&mut inner_payload, 0x0009);

        let mut nest_payload = Vec::new();
        push_u16(&mut nest_payload, 2);
        push_u16(&mut nest_payload, anon);
        push_u16(&mut nest_payload, named_nested);

        let raw = b.finish(
            outer,
            obj,
            &[(ACC_PRIVATE, priv_f, int_desc), (0x0001, pub_f, int_desc)],
            &[
                (0x0008, clinit, void_desc, vec![(code_attr, vec![0; 12])]),
                (
                    ACC_PRIVATE | 0x0008,
                    priv_m,
                    void_desc,
                    vec![(code_attr, vec![0; 12])],
                ),
                (
                    ACC_SYNTHETIC | 0x0008,
                    synth_m,
                    void_desc,
                    vec![(code_attr, vec![0; 12])],
                ),
                (
                    ACC_SYNTHETIC | ACC_BRIDGE | 0x0001,
                    bridge_m,
                    void_desc,
                    vec![(code_attr, vec![0; 12])],
                ),
                (
                    0x0009,
                    pub_m,
                    void_desc,
                    vec![(code_attr, vec![0; 12]), (sig_attr, vec![0, 0])],
                ),
            ],
            &[
                (bsm_attr, vec![0, 0]),
                (inner_attr, inner_payload),
                (nest_attr, nest_payload),
            ],
        );

        let filtered = filter_class(&raw).unwrap().expect("outer class is kept");
        let summary = abi_summary(&filtered);
        assert_eq!(summary.fields, vec![b"visible".to_vec()]);
        assert_eq!(summary.methods, vec![b"bridge".to_vec(), b"use".to_vec()]);
        assert_eq!(
            summary.attrs,
            vec![b"InnerClasses".to_vec(), b"NestMembers".to_vec()]
        );
    }

    #[test]
    fn drops_anonymous_local_and_classes_nested_inside_them() {
        let mut b = TestClassBuilder::new();
        let anon = b.class("p/Outer$1");
        let deeper = b.class("p/Outer$1$Deep");
        let obj = b.class("java/lang/Object");
        let deep_name = b.utf8("Deep");
        let enc_attr = b.utf8("EnclosingMethod");
        let inner_attr = b.utf8("InnerClasses");

        let anon_raw = b.finish(anon, obj, &[], &[], &[(enc_attr, vec![0, 0, 0, 0])]);
        assert_eq!(filter_class(&anon_raw).unwrap(), None);

        let mut deep_inners = Vec::new();
        push_u16(&mut deep_inners, 2);
        push_u16(&mut deep_inners, anon);
        push_u16(&mut deep_inners, 0);
        push_u16(&mut deep_inners, 0);
        push_u16(&mut deep_inners, 0);
        push_u16(&mut deep_inners, deeper);
        push_u16(&mut deep_inners, anon);
        push_u16(&mut deep_inners, deep_name);
        push_u16(&mut deep_inners, 0);
        let deep_raw = b.finish(deeper, obj, &[], &[], &[(inner_attr, deep_inners)]);
        assert_eq!(filter_class(&deep_raw).unwrap(), None);
    }

    #[test]
    fn neutralizes_dynamic_and_invokedynamic_when_stripping_bootstrap_methods() {
        let mut b = TestClassBuilder::new();
        let this = b.class("p/DynHost");
        let obj = b.class("java/lang/Object");
        let priv_f = b.utf8("secret");
        let pub_f = b.utf8("visible");
        let int_desc = b.utf8("I");
        let void_desc = b.utf8("()V");
        let dyn_nat = b.name_and_type(pub_f, int_desc);
        let dyn_cp = b.dynamic(0, dyn_nat);
        let indy_nat = b.name_and_type(pub_f, void_desc);
        let indy_cp = b.invoke_dynamic(0, indy_nat);
        let priv_m = b.utf8("helper");
        let pub_m = b.utf8("use");
        let code_attr = b.utf8("Code");
        let sig_attr = b.utf8("Signature");
        let sig_utf8 = b.utf8("()Ljava/lang/Object;");
        let bsm_attr = b.utf8("BootstrapMethods");

        let mut sig_payload = Vec::new();
        push_u16(&mut sig_payload, sig_utf8);

        let raw = b.finish(
            this,
            obj,
            &[(ACC_PRIVATE, priv_f, int_desc), (0x0001, pub_f, int_desc)],
            &[
                (
                    ACC_PRIVATE,
                    priv_m,
                    void_desc,
                    vec![(code_attr, vec![0; 12])],
                ),
                (
                    0x0001,
                    pub_m,
                    void_desc,
                    vec![(code_attr, vec![0; 12]), (sig_attr, sig_payload)],
                ),
            ],
            &[(bsm_attr, vec![0, 0])],
        );

        let filtered = filter_class(&raw).unwrap().expect("class is kept");
        let summary = abi_summary(&filtered);
        assert_eq!(summary.fields, vec![b"visible".to_vec()]);
        assert_eq!(summary.methods, vec![b"use".to_vec()]);
        assert!(summary.attrs.is_empty());

        // Inspect raw constant pool: same count, tag 17 & 18 slots overwritten with
        // CONSTANT_Integer(0), and later CP indices remain intact.
        assert_eq!(&raw[8..10], &filtered[8..10]);
        let mut reader = ClassBytes::new(&filtered);
        reader.skip(8).unwrap();
        let cp_count = usize::from(reader.read_u16().unwrap());
        let mut tags = vec![0u8; cp_count];
        let mut index = 1usize;
        while index < cp_count {
            let tag = reader.read_u8().unwrap();
            tags[index] = tag;
            match tag {
                1 => {
                    let len = usize::from(reader.read_u16().unwrap());
                    reader.skip(len).unwrap();
                }
                3 | 4 | 9 | 10 | 11 | 12 => {
                    if index == usize::from(dyn_cp) || index == usize::from(indy_cp) {
                        assert_eq!(tag, CONSTANT_INTEGER);
                        assert_eq!(reader.take(4).unwrap(), &[0, 0, 0, 0]);
                    } else {
                        reader.skip(4).unwrap();
                    }
                }
                5 | 6 => {
                    reader.skip(8).unwrap();
                    index += 1;
                }
                7 | 8 | 16 | 19 | 20 => reader.skip(2).unwrap(),
                15 => reader.skip(3).unwrap(),
                other => panic!("unexpected CP tag {other} at index {index}"),
            }
            index += 1;
        }
        assert_eq!(tags[usize::from(dyn_cp)], CONSTANT_INTEGER);
        assert_eq!(tags[usize::from(indy_cp)], CONSTANT_INTEGER);

        let mut cp_reader = ClassBytes::new(&filtered);
        cp_reader.skip(8).unwrap();
        let parsed_cp = parse_constant_pool(&mut cp_reader).unwrap();
        assert_eq!(
            parsed_cp.utf8(sig_utf8),
            Some(b"()Ljava/lang/Object;".as_slice())
        );
    }

    #[test]
    fn rejects_invalid_or_truncated_classfile() {
        assert!(filter_class(b"not a class").is_err());
        assert!(filter_class(&[0xCA, 0xFE, 0xBA, 0xBE, 0, 0]).is_err());
    }
}
