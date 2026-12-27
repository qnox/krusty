//! A type's structural byte encoding, for digesting a value: two values encode alike only when
//! they are structurally equal. The bytes are the same in every process, since a name or type
//! handle is encoded by what it names, never by its interner id.
//!
//! Every value is self-delimiting (a fixed width, or a length or variant index first), so no
//! encoding is a prefix of another of the same type. Derive it with
//! `#[derive(Canonical)]`, which covers every field a type declares.

use std::sync::Arc;

pub use krusty_canonical_derive::Canonical;

pub trait Canonical {
    /// Appends this value's encoding to `out`.
    fn encode(&self, out: &mut Vec<u8>);
}

macro_rules! fixed_width {
    ($($integer:ty),*) => {$(
        impl Canonical for $integer {
            fn encode(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
        }
    )*};
}

fixed_width!(u8, i8, u16, i16, u32, i32, u64, i64);

impl Canonical for usize {
    fn encode(&self, out: &mut Vec<u8>) {
        (*self as u64).encode(out);
    }
}

impl Canonical for bool {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
}

/// By bit pattern, so every floating value, NaN payloads and signed zeros included, is its own.
impl Canonical for f32 {
    fn encode(&self, out: &mut Vec<u8>) {
        self.to_bits().encode(out);
    }
}

impl Canonical for f64 {
    fn encode(&self, out: &mut Vec<u8>) {
        self.to_bits().encode(out);
    }
}

impl Canonical for str {
    fn encode(&self, out: &mut Vec<u8>) {
        self.len().encode(out);
        out.extend_from_slice(self.as_bytes());
    }
}

impl Canonical for String {
    fn encode(&self, out: &mut Vec<u8>) {
        self.as_str().encode(out);
    }
}

impl<T: Canonical> Canonical for [T] {
    fn encode(&self, out: &mut Vec<u8>) {
        self.len().encode(out);
        for item in self {
            item.encode(out);
        }
    }
}

impl<T: Canonical> Canonical for Vec<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        self.as_slice().encode(out);
    }
}

impl<T: Canonical> Canonical for Option<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        match self {
            None => out.push(0),
            Some(value) => {
                out.push(1);
                value.encode(out);
            }
        }
    }
}

impl<T: Canonical + ?Sized> Canonical for &T {
    fn encode(&self, out: &mut Vec<u8>) {
        (**self).encode(out);
    }
}

impl<T: Canonical + ?Sized> Canonical for Box<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        (**self).encode(out);
    }
}

impl<T: Canonical + ?Sized> Canonical for Arc<T> {
    fn encode(&self, out: &mut Vec<u8>) {
        (**self).encode(out);
    }
}

macro_rules! tuples {
    ($(($($item:ident),+))*) => {$(
        impl<$($item: Canonical),+> Canonical for ($($item,)+) {
            #[allow(non_snake_case)]
            fn encode(&self, out: &mut Vec<u8>) {
                let ($($item,)+) = self;
                $($item.encode(out);)+
            }
        }
    )*};
}

tuples!((A, B)(A, B, C));

#[cfg(test)]
mod tests {
    use super::Canonical;
    use crate::types::Ty;

    fn encoded(value: &(impl Canonical + ?Sized)) -> Vec<u8> {
        let mut out = Vec::new();
        value.encode(&mut out);
        out
    }

    #[derive(Canonical, Clone)]
    struct Declaration {
        name: String,
        descriptor: String,
        parameters: Vec<Option<u8>>,
        shape: Shape,
    }

    #[derive(Canonical, Clone)]
    enum Shape {
        Plain,
        Wide,
        Sized(u16),
        Named { name: String, ty: Ty },
    }

    #[test]
    fn every_field_and_variant_enters_the_encoding() {
        let base = Declaration {
            name: "a".to_string(),
            descriptor: "b".to_string(),
            parameters: vec![None],
            shape: Shape::Plain,
        };
        let changed = [
            Declaration {
                name: "c".to_string(),
                ..base.clone()
            },
            Declaration {
                descriptor: "c".to_string(),
                ..base.clone()
            },
            Declaration {
                parameters: vec![Some(0)],
                ..base.clone()
            },
            Declaration {
                shape: Shape::Wide,
                ..base.clone()
            },
            Declaration {
                shape: Shape::Sized(0),
                ..base.clone()
            },
            Declaration {
                shape: Shape::Named {
                    name: "a".to_string(),
                    ty: Ty::Int,
                },
                ..base.clone()
            },
            Declaration {
                shape: Shape::Named {
                    name: "a".to_string(),
                    ty: Ty::nullable(Ty::Int),
                },
                ..base.clone()
            },
        ];
        let mut encodings = changed.iter().map(encoded).collect::<Vec<_>>();
        encodings.push(encoded(&base));
        let count = encodings.len();
        encodings.sort();
        encodings.dedup();
        assert_eq!(encodings.len(), count);
    }

    /// Lengths delimit the values, so moving a boundary between two of them changes the bytes.
    #[test]
    fn adjacent_values_do_not_run_together() {
        assert_ne!(encoded(&("ab", "c")), encoded(&("a", "bc")));
        assert_ne!(
            encoded(&(vec![1u8], Vec::<u8>::new())),
            encoded(&(Vec::<u8>::new(), vec![1u8]))
        );
    }

    #[test]
    fn floating_values_are_told_apart_by_their_bits() {
        assert_ne!(encoded(&0.0f64), encoded(&-0.0f64));
        assert_ne!(
            encoded(&f32::from_bits(0x7fc0_0000)),
            encoded(&f32::from_bits(0x7fc0_0001))
        );
    }

    /// A name handle is encoded by the name, so the bytes hold in any process.
    #[test]
    fn a_type_name_is_encoded_by_its_name() {
        assert_eq!(
            encoded(&crate::type_name("demo/Canonical")),
            encoded("demo/Canonical")
        );
    }
}
