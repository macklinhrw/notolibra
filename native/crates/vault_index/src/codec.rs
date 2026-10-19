//! A small binary encoding for the cache's rows: lengths and integers as
//! LEB128 varints, strings as UTF-8 bytes. Decoding checks every length
//! and returns `None` on anything malformed, so a damaged row is a cache
//! miss, never wrong content.

/// Bytes being written.
#[derive(Default)]
pub struct Writer(pub Vec<u8>);

/// Bytes being read.
pub struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, at: 0 }
    }

    /// Whether every byte was read.
    pub fn done(&self) -> bool {
        self.at == self.bytes.len()
    }

    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let slice = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }
}

impl Writer {
    pub fn varint(&mut self, mut value: u64) {
        while value >= 0x80 {
            self.0.push((value as u8) | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }
}

impl Reader<'_> {
    pub fn varint(&mut self) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *self.bytes.get(self.at)?;
            self.at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }
}

/// A type the cache can store.
pub trait Codec: Sized {
    fn put(&self, w: &mut Writer);
    fn get(r: &mut Reader) -> Option<Self>;
}

impl Codec for u64 {
    fn put(&self, w: &mut Writer) {
        w.varint(*self);
    }
    fn get(r: &mut Reader) -> Option<Self> {
        r.varint()
    }
}

impl Codec for usize {
    fn put(&self, w: &mut Writer) {
        w.varint(*self as u64);
    }
    fn get(r: &mut Reader) -> Option<Self> {
        usize::try_from(r.varint()?).ok()
    }
}

impl Codec for u16 {
    fn put(&self, w: &mut Writer) {
        w.varint(u64::from(*self));
    }
    fn get(r: &mut Reader) -> Option<Self> {
        u16::try_from(r.varint()?).ok()
    }
}

impl Codec for i64 {
    fn put(&self, w: &mut Writer) {
        // Zigzag, so small negatives stay short.
        w.varint(((*self << 1) ^ (*self >> 63)) as u64);
    }
    fn get(r: &mut Reader) -> Option<Self> {
        let v = r.varint()?;
        Some(((v >> 1) as i64) ^ -((v & 1) as i64))
    }
}

impl Codec for bool {
    fn put(&self, w: &mut Writer) {
        w.0.push(u8::from(*self));
    }
    fn get(r: &mut Reader) -> Option<Self> {
        match r.take(1)?[0] {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}

impl Codec for f64 {
    fn put(&self, w: &mut Writer) {
        w.0.extend_from_slice(&self.to_le_bytes());
    }
    fn get(r: &mut Reader) -> Option<Self> {
        Some(f64::from_le_bytes(r.take(8)?.try_into().ok()?))
    }
}

impl Codec for String {
    fn put(&self, w: &mut Writer) {
        w.varint(self.len() as u64);
        w.0.extend_from_slice(self.as_bytes());
    }
    fn get(r: &mut Reader) -> Option<Self> {
        let n = usize::get(r)?;
        std::str::from_utf8(r.take(n)?).ok().map(str::to_owned)
    }
}

impl<T: Codec> Codec for Option<T> {
    fn put(&self, w: &mut Writer) {
        match self {
            None => w.0.push(0),
            Some(value) => {
                w.0.push(1);
                value.put(w);
            }
        }
    }
    fn get(r: &mut Reader) -> Option<Self> {
        match r.take(1)?[0] {
            0 => Some(None),
            1 => Some(Some(T::get(r)?)),
            _ => None,
        }
    }
}

impl<T: Codec> Codec for Vec<T> {
    fn put(&self, w: &mut Writer) {
        w.varint(self.len() as u64);
        for item in self {
            item.put(w);
        }
    }
    fn get(r: &mut Reader) -> Option<Self> {
        let n = usize::get(r)?;
        // A length can't promise more items than bytes left.
        if n > r.bytes.len() - r.at {
            return None;
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            out.push(T::get(r)?);
        }
        Some(out)
    }
}

impl<A: Codec, B: Codec> Codec for (A, B) {
    fn put(&self, w: &mut Writer) {
        self.0.put(w);
        self.1.put(w);
    }
    fn get(r: &mut Reader) -> Option<Self> {
        Some((A::get(r)?, B::get(r)?))
    }
}

impl<A: Codec, B: Codec, C: Codec> Codec for (A, B, C) {
    fn put(&self, w: &mut Writer) {
        self.0.put(w);
        self.1.put(w);
        self.2.put(w);
    }
    fn get(r: &mut Reader) -> Option<Self> {
        Some((A::get(r)?, B::get(r)?, C::get(r)?))
    }
}

impl Codec for markdown::NodeKind {
    fn put(&self, w: &mut Writer) {
        (*self as u16).put(w);
    }
    fn get(r: &mut Reader) -> Option<Self> {
        markdown::NodeKind::ALL.get(usize::from(u16::get(r)?)).copied()
    }
}

/// `Codec` for a struct with public fields, field by field in order.
macro_rules! fields {
    ($ty:path { $($field:ident),* $(,)? }) => {
        impl $crate::codec::Codec for $ty {
            fn put(&self, w: &mut $crate::codec::Writer) {
                $( $crate::codec::Codec::put(&self.$field, w); )*
            }
            fn get(r: &mut $crate::codec::Reader) -> Option<Self> {
                Some(Self { $( $field: $crate::codec::Codec::get(r)?, )* })
            }
        }
    };
}
pub(crate) use fields;

/// Encodes one value.
pub fn encode<T: Codec>(value: &T) -> Vec<u8> {
    let mut w = Writer::default();
    value.put(&mut w);
    w.0
}

/// Decodes one value that fills `bytes` exactly.
pub fn decode<T: Codec>(bytes: &[u8]) -> Option<T> {
    let mut r = Reader::new(bytes);
    let value = T::get(&mut r)?;
    r.done().then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_refuses_damage() {
        let value: (Vec<String>, Option<i64>, (f64, bool)) = (vec!["a".into(), "ü".into()], Some(-5), (1.5, true));
        let bytes = encode(&value);
        assert_eq!(decode::<(Vec<String>, Option<i64>, (f64, bool))>(&bytes), Some(value));
        // Truncated, extended, or a length past the end: all refused.
        assert!(decode::<(Vec<String>, Option<i64>, (f64, bool))>(&bytes[..bytes.len() - 1]).is_none());
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(decode::<(Vec<String>, Option<i64>, (f64, bool))>(&longer).is_none());
        assert!(decode::<Vec<String>>(&[0xff, 0xff, 0x7f]).is_none());
        assert!(decode::<String>(&[2, 0xff, 0xfe]).is_none(), "not UTF-8");
        assert_eq!(decode::<u64>(&encode(&u64::MAX)), Some(u64::MAX));
        assert_eq!(decode::<i64>(&encode(&i64::MIN)), Some(i64::MIN));
    }
}
