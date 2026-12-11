//! The tensor file's container (safetensors, part 1, 2.1): names, dtypes, shapes and byte ranges, and nothing about
//! what a tensor means.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

/// A tensor's element type. All are little-endian.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dtype {
    /// One unsigned byte.
    U8,
    /// IEEE 754 binary16, two bytes.
    F16,
    /// IEEE 754 binary32, four bytes.
    F32,
    /// Two's-complement 64-bit integer, eight bytes.
    I64,
}

impl Dtype {
    /// The bytes one element takes.
    pub fn size(self) -> usize {
        match self {
            Dtype::U8 => 1,
            Dtype::F16 => 2,
            Dtype::F32 => 4,
            Dtype::I64 => 8,
        }
    }

    fn named(name: &str) -> Option<Dtype> {
        match name {
            "U8" => Some(Dtype::U8),
            "F16" => Some(Dtype::F16),
            "F32" => Some(Dtype::F32),
            "I64" => Some(Dtype::I64),
            _ => None,
        }
    }
}

/// Why a tensor file was refused (part 1, 2.1, ruling E5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TensorFileError {
    /// Shorter than the 8 bytes that give the header's length.
    TooShort,
    /// The header's length runs past the end of the file.
    HeaderOutOfBounds,
    /// The header is not UTF-8 JSON.
    HeaderNotJson,
    /// A key appears twice in one object, at any level of the header.
    DuplicateKey,
    /// The header is not a JSON object.
    HeaderNotObject,
    /// `__metadata__` is not an object.
    BadMetadata,
    /// An entry is not an object with a known `dtype`, a `shape` of non-negative integers and exactly two
    /// integer `data_offsets`.
    BadEntry {
        /// The tensor's name.
        name: String,
    },
    /// An entry's range is not `start <= end <= data length`.
    OutOfRange {
        /// The tensor's name.
        name: String,
    },
    /// An entry's range does not hold exactly its element count times its dtype's size (or that overflows).
    SizeMismatch {
        /// The tensor's name.
        name: String,
    },
    /// Two entries' byte ranges overlap.
    Overlap {
        /// The later tensor's name.
        name: String,
    },
}

/// Why a tensor the engine asked for cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TensorError {
    /// The file has no tensor of that name.
    Missing {
        /// The name asked for.
        name: String,
    },
    /// The tensor has another dtype.
    WrongDtype {
        /// The tensor's name.
        name: String,
        /// The dtype asked for.
        expected: Dtype,
        /// The tensor's dtype.
        found: Dtype,
    },
    /// The tensor has another shape.
    WrongShape {
        /// The tensor's name.
        name: String,
        /// The shape asked for.
        expected: Vec<usize>,
        /// The tensor's shape.
        found: Vec<usize>,
    },
}

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    dtype: Dtype,
    shape: Vec<usize>,
    /// Absolute byte range in the file.
    start: usize,
    end: usize,
}

/// A parsed tensor file holding its own bytes. Every entry passed every check, so each [`Tensor`] it gives is a
/// view of exactly its own bytes.
pub struct TensorFile {
    bytes: Vec<u8>,
    /// In data order.
    entries: Vec<Entry>,
    index: BTreeMap<String, usize>,
    metadata: BTreeMap<String, String>,
}

impl fmt::Debug for TensorFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TensorFile")
            .field("bytes", &self.bytes.len())
            .field("tensors", &self.entries.len())
            .field("metadata", &self.metadata)
            .finish()
    }
}

impl TensorFile {
    /// Parses a safetensors file held in memory, keeping its bytes. Refuses, with the first reason found: a file
    /// under 8 bytes; a header length that overflows or runs past the end; a header that is not a JSON object
    /// (trailing whitespace is allowed); a duplicate key anywhere in it; a `__metadata__` that is not an object
    /// (its non-string values are ignored); an entry without a known dtype (`U8`, `F16`, `F32`, `I64`), a shape
    /// of non-negative integers and exactly two offsets; `start > end` or `end` past the data; a range whose
    /// length is not the element count (1 for a 0-dimensional shape) times the dtype's size; overlapping ranges.
    /// Gaps between ranges are allowed.
    pub fn parse(bytes: Vec<u8>) -> Result<TensorFile, TensorFileError> {
        let length: [u8; 8] = bytes
            .get(..8)
            .and_then(|b| b.try_into().ok())
            .ok_or(TensorFileError::TooShort)?;
        let header_end = usize::try_from(u64::from_le_bytes(length))
            .ok()
            .and_then(|h| h.checked_add(8))
            .filter(|&end| end <= bytes.len())
            .ok_or(TensorFileError::HeaderOutOfBounds)?;
        let header = parse_strict(&bytes[8..header_end])?;
        let Value::Object(header) = header else {
            return Err(TensorFileError::HeaderNotObject);
        };
        let data_length = bytes.len() - header_end;
        let mut metadata = BTreeMap::new();
        let mut entries = Vec::with_capacity(header.len());
        for (name, value) in header {
            if name == "__metadata__" {
                let Value::Object(values) = value else {
                    return Err(TensorFileError::BadMetadata);
                };
                for (key, value) in values {
                    if let Value::String(text) = value {
                        metadata.insert(key, text);
                    }
                }
                continue;
            }
            let (dtype, shape, start, end) = read_entry(&value)
                .ok_or_else(|| TensorFileError::BadEntry { name: name.clone() })?;
            if start > end || end > data_length as u64 {
                return Err(TensorFileError::OutOfRange { name });
            }
            let expected = shape
                .iter()
                .try_fold(1usize, |count, &d| count.checked_mul(d))
                .and_then(|count| count.checked_mul(dtype.size()));
            if expected != Some((end - start) as usize) {
                return Err(TensorFileError::SizeMismatch { name });
            }
            entries.push(Entry {
                name,
                dtype,
                shape,
                start: header_end + start as usize,
                end: header_end + end as usize,
            });
        }
        entries.sort_by_key(|e| (e.start, e.end));
        // An empty range holds no byte, so it overlaps nothing, wherever it sits.
        let mut end_so_far = 0;
        for entry in entries.iter().filter(|e| e.start < e.end) {
            if entry.start < end_so_far {
                return Err(TensorFileError::Overlap {
                    name: entry.name.clone(),
                });
            }
            end_so_far = entry.end;
        }
        let index = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.name.clone(), i))
            .collect();
        Ok(TensorFile {
            bytes,
            entries,
            index,
            metadata,
        })
    }

    /// The tensor called `name`.
    pub fn tensor(&self, name: &str) -> Result<Tensor<'_>, TensorError> {
        let entry = self
            .index
            .get(name)
            .map(|&i| &self.entries[i])
            .ok_or_else(|| TensorError::Missing {
                name: name.to_owned(),
            })?;
        Ok(Tensor {
            name: &entry.name,
            dtype: entry.dtype,
            shape: &entry.shape,
            bytes: &self.bytes[entry.start..entry.end],
        })
    }

    /// Every tensor's name, in the order of their data.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// A string value of `__metadata__`, such as `format`.
    pub fn metadata(&self, key: &str) -> Option<&str> {
        self.metadata.get(key).map(String::as_str)
    }

    /// The number of tensors.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the file holds no tensor.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// An entry's dtype, shape and relative range, if it is well formed.
fn read_entry(value: &Value) -> Option<(Dtype, Vec<usize>, u64, u64)> {
    let dtype = Dtype::named(value.get("dtype")?.as_str()?)?;
    let shape = value
        .get("shape")?
        .as_array()?
        .iter()
        .map(|d| d.as_u64().and_then(|d| usize::try_from(d).ok()))
        .collect::<Option<Vec<_>>>()?;
    let offsets = value.get("data_offsets")?.as_array()?;
    let [start, end] = offsets.as_slice() else {
        return None;
    };
    Some((dtype, shape, start.as_u64()?, end.as_u64()?))
}

/// One tensor: a view of exactly its own bytes, with its dtype and shape.
#[derive(Clone, Copy, Debug)]
pub struct Tensor<'a> {
    name: &'a str,
    dtype: Dtype,
    shape: &'a [usize],
    bytes: &'a [u8],
}

impl<'a> Tensor<'a> {
    /// Its name.
    pub fn name(&self) -> &'a str {
        self.name
    }

    /// Its element type.
    pub fn dtype(&self) -> Dtype {
        self.dtype
    }

    /// Its shape, outermost dimension first; empty for a 0-dimensional tensor.
    pub fn shape(&self) -> &'a [usize] {
        self.shape
    }

    /// Its element count: the product of its shape, 1 for a 0-dimensional tensor.
    pub fn len(&self) -> usize {
        self.bytes.len() / self.dtype.size()
    }

    /// Whether it has no element (a dimension is 0).
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Its bytes, little-endian, `len() * dtype().size()` of them.
    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// This tensor, if it has exactly `dtype` and `shape`: `WrongDtype` or `WrongShape` (dtype first) otherwise.
    pub fn expect(self, dtype: Dtype, shape: &[usize]) -> Result<Tensor<'a>, TensorError> {
        self.require(dtype)?;
        if self.shape != shape {
            return Err(TensorError::WrongShape {
                name: self.name.to_owned(),
                expected: shape.to_vec(),
                found: self.shape.to_vec(),
            });
        }
        Ok(self)
    }

    /// The bytes of a `U8` tensor.
    pub fn u8s(&self) -> Result<&'a [u8], TensorError> {
        self.require(Dtype::U8)?;
        Ok(self.bytes)
    }

    /// The raw bits of an `F16` tensor's elements, in order. Widening them is the kernels' (ruling E9).
    pub fn f16_bits(&self) -> Result<impl ExactSizeIterator<Item = u16> + 'a, TensorError> {
        self.require(Dtype::F16)?;
        Ok(self
            .bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b)))
    }

    /// The elements of an `F32` tensor, in order, bit for bit.
    pub fn f32s(&self) -> Result<impl ExactSizeIterator<Item = f32> + 'a, TensorError> {
        self.require(Dtype::F32)?;
        Ok(self
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b)))
    }

    /// The elements of an `I64` tensor, in order.
    pub fn i64s(&self) -> Result<impl ExactSizeIterator<Item = i64> + 'a, TensorError> {
        self.require(Dtype::I64)?;
        Ok(self
            .bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| i64::from_le_bytes(*b)))
    }

    fn require(&self, dtype: Dtype) -> Result<(), TensorError> {
        if self.dtype == dtype {
            Ok(())
        } else {
            Err(TensorError::WrongDtype {
                name: self.name.to_owned(),
                expected: dtype,
                found: self.dtype,
            })
        }
    }
}

/// Parses JSON, refusing a duplicate key in any object. Only a duplicate key is `DuplicateKey`; anything else the
/// parser refuses (bad syntax, a number out of range, a lone surrogate, nesting deeper than serde_json's limit of
/// 128) is `HeaderNotJson`.
fn parse_strict(text: &[u8]) -> Result<Value, TensorFileError> {
    let duplicate = Cell::new(false);
    let mut deserializer = serde_json::Deserializer::from_slice(text);
    let parsed = Strict(&duplicate)
        .deserialize(&mut deserializer)
        .and_then(|value| deserializer.end().map(|()| value));
    match parsed {
        Ok(value) => Ok(value),
        Err(_) if duplicate.get() => Err(TensorFileError::DuplicateKey),
        Err(_) => Err(TensorFileError::HeaderNotJson),
    }
}

/// Reads one JSON value with every object's keys required to be distinct, and notes in the cell when a key is not.
#[derive(Clone, Copy)]
struct Strict<'a>(&'a Cell<bool>);

impl<'de> DeserializeSeed<'de> for Strict<'_> {
    type Value = Value;

    fn deserialize<D: de::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(Value::Number(v.into()))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(Number::from_f64(v).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }

    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(self)? {
            items.push(item);
        }
        Ok(Value::Array(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut object = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if object.contains_key(&key) {
                self.0.set(true);
                return Err(de::Error::custom("duplicate key"));
            }
            let value = map.next_value_seed(self)?;
            object.insert(key, value);
        }
        Ok(Value::Object(object))
    }
}
