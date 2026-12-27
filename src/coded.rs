//! Messages that are no JSON: `data: avro` and `data: protobuf` of an `events`
//! block.
//!
//! ```text
//! type Parcel from "parcel.avsc"
//! events depot {
//!   url: KAFKA_URL
//!   data: avro
//!   registry: SCHEMAS_URL
//!   hear "parcels" as depot { on any p: Parcel emit parcel_seen(p) }
//! }
//! ```
//!
//! What says how the bytes are read is the file its type is read from. A
//! message that says itself what it holds (`application/avro`) is read as
//! that, whatever the block says.

use crate::ast::{File, Type};
use crate::avro::{self, Schema};
use prost_reflect::prost::Message as _;
use prost_reflect::prost_types::{DescriptorProto, EnumDescriptorProto, FileDescriptorProto};
use prost_reflect::MessageDescriptor;
use serde_json::Value;

/// What a message holds its value in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Avro,
    Protobuf,
}

impl Sort {
    /// By what a message says it holds.
    pub fn of_content(kind: &str) -> Option<Sort> {
        let of = kind.split(';').next().unwrap_or("").to_ascii_lowercase();
        match () {
            // (Whole events in either: not read.)
            _ if of.contains("cloudevents") || of.ends_with("+json") => None,
            _ if of.contains("protobuf") => Some(Sort::Protobuf),
            _ if of.contains("avro") => Some(Sort::Avro),
            _ => None,
        }
    }

    /// What a message of it says it holds.
    pub fn content(self) -> &'static str {
        match self {
            Sort::Avro => "application/avro",
            Sort::Protobuf => "application/protobuf",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Sort::Avro => "avro",
            Sort::Protobuf => "protobuf",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Sort::Avro => "Avro",
            Sort::Protobuf => "Protobuf",
        }
    }

    /// A type of it, as a program declares it.
    pub fn declared(self, name: &str) -> String {
        match self {
            Sort::Avro => format!("`type {name} from \"parcel.avsc\"`"),
            Sort::Protobuf => format!("`type {name} from \"parcel.proto#Parcel\"`"),
        }
    }
}

/// How the values of a type go as bytes, by the file it is read from.
#[derive(Debug, Clone)]
pub enum Wire {
    Avro(Schema),
    /// With the text of its `.proto`.
    Message(MessageDescriptor, String),
}

/// What a message was written by, as a registry has it.
#[derive(Debug, Clone, PartialEq)]
pub enum Writer {
    Avro(Schema),
    /// The whole name of the message.
    Message(String),
}

/// The value of a message that is no JSON, before a line of the program says
/// as which type it is read.
#[derive(Debug, Clone, PartialEq)]
pub struct Raw {
    pub sort: Sort,
    /// None in a test, which writes the value: that is put in bytes, and read.
    pub bytes: Option<Vec<u8>>,
    pub writer: Option<Writer>,
}

/// What came of reading one.
pub enum Got {
    Value(Value),
    /// It is another type's, by the name it was written under.
    Another(String),
}

/// What a registry's tools put before a value: a 0 and the number of the
/// schema, in four bytes.
pub fn head(bytes: &[u8]) -> Option<(u32, &[u8])> {
    match bytes {
        [0, a, b, c, d, rest @ ..] => Some((u32::from_be_bytes([*a, *b, *c, *d]), rest)),
        _ => None,
    }
}

/// After that head, a Protobuf value says which message of the file it is:
/// how many steps, and each; a 0 alone is the first.
pub fn steps(bytes: &[u8]) -> Option<(Vec<usize>, &[u8])> {
    let mut at = 0;
    let mut one = || {
        let mut n = 0u64;
        for i in 0..5 {
            let b = *bytes.get(at)?;
            at += 1;
            n |= ((b & 0x7f) as u64) << (7 * i);
            if b & 0x80 == 0 {
                // (Zigzag, though none is below 0.)
                return (n & 1 == 0).then_some((n >> 1) as usize);
            }
        }
        None
    };
    let n = one()?;
    if n == 0 {
        return Some((vec![0], &bytes[at..]));
    }
    let all = (0..n.min(100)).map(|_| one()).collect::<Option<Vec<_>>>()?;
    Some((all, &bytes[at..]))
}

/// The steps of a message in its file, as they stand before its value.
fn stepped(m: &MessageDescriptor) -> Vec<u8> {
    // (4, 0, 3, 1: the second message in the first of the file.)
    let steps: Vec<i32> = m.path().iter().skip(1).step_by(2).copied().collect();
    let mut out = vec![];
    let mut put = |n: u64| {
        let mut n = n << 1;
        while n > 0x7f {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    };
    match steps[..] {
        [0] => put(0),
        _ => {
            put(steps.len() as u64);
            steps.iter().for_each(|n| put(*n as u64));
        }
    }
    out
}

impl Wire {
    pub fn sort(&self) -> Sort {
        match self {
            Wire::Avro(_) => Sort::Avro,
            Wire::Message(..) => Sort::Protobuf,
        }
    }

    pub fn encoded(&self, v: &Value) -> Result<Vec<u8>, String> {
        match self {
            Wire::Avro(s) => s.encoded(v).map_err(avro::told),
            Wire::Message(m, _) => crate::proto::encoded(m, v),
        }
    }

    /// The same with what a registry's tools put before it.
    pub fn numbered(&self, id: u32, bytes: Vec<u8>) -> Vec<u8> {
        let mut out = vec![0];
        out.extend(id.to_be_bytes());
        if let Wire::Message(m, _) = self {
            out.extend(stepped(m));
        }
        out.extend(bytes);
        out
    }

    fn decoded(&self, bytes: &[u8], writer: Option<&Writer>) -> Result<Got, String> {
        match (self, writer) {
            (Wire::Avro(own), Some(Writer::Avro(w))) => {
                if !avro::same_name(w, own) {
                    return Ok(Got::Another(w.name()));
                }
                avro::read(w, own, bytes).map(Got::Value)
            }
            (Wire::Avro(own), _) => {
                // One that says the sum of what it was written by.
                let sum = own.sum().to_le_bytes();
                let of = match bytes {
                    [0xc3, 0x01, rest @ ..] if rest.starts_with(&sum) => &rest[8..],
                    all => all,
                };
                let read = avro::read(own, own, of).map(Got::Value);
                read.map_err(|m| match bytes {
                    [0xc3, 0x01, ..] if bytes.len() >= 10 => format!(
                        "it was written by another schema than the program's, which it says by its sum alone: {m}"
                    ),
                    [0, _, _, _, _, ..] => format!(
                        "{m}. It begins as what goes with a schema registry does: `registry: SCHEMAS_URL` in the block says where that is"
                    ),
                    _ => format!("{m}. (Read as if it was written by the program's own schema: the bytes do not say)"),
                })
            }
            (Wire::Message(m, _), Some(Writer::Message(n))) if n != m.full_name() => {
                Ok(Got::Another(n.clone()))
            }
            (Wire::Message(m, _), _) => crate::proto::decoded(m, bytes)
                .map(Got::Value)
                .map_err(|e| e.replacen("what it answered is", "it is", 1)),
        }
    }
}

/// How the values of a type go, if it is read from such a file.
pub fn of<'f>(file: &'f File, ty: &Type) -> Option<&'f Wire> {
    match ty.solid() {
        Type::Named(n) => file.wires.get(n).map(|w| &**w),
        _ => None,
    }
}

impl Raw {
    /// As the type of a line. `said`: the value a test writes.
    pub fn read(&self, file: &File, ty: &Type, said: &Value) -> Result<Got, String> {
        if let (Type::Json, Some(Writer::Avro(w)), Some(b)) =
            (ty.solid(), &self.writer, &self.bytes)
        {
            return avro::read(w, w, b).map(Got::Value);
        }
        let name = crate::expr::type_name(ty.solid());
        let own = of(file, ty).filter(|w| w.sort() == self.sort);
        let own = own.ok_or_else(|| {
            format!(
                "it is in {}, and `{name}` is not read from a schema of that: {}",
                self.sort.name(),
                self.sort.declared(&name)
            )
        })?;
        match &self.bytes {
            Some(b) => own.decoded(b, self.writer.as_ref()),
            None => own.decoded(&own.encoded(said)?, None),
        }
    }
}

/// A `.proto` as a registry has it: its text, or what a compiler made of it,
/// in base64.
enum Kept {
    Text(FileDescriptorProto),
    Made(FileDescriptorProto),
}

fn kept(text: &str) -> Result<Kept, String> {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let made = (b64.decode(text.trim()).ok())
        .and_then(|b| FileDescriptorProto::decode(&b[..]).ok())
        .filter(|f| !f.message_type.is_empty());
    if let Some(f) = made {
        return Ok(Kept::Made(f));
    }
    let f = protox::file::File::from_source("x.proto", text)
        .map_err(|e| crate::expr::short(&e.to_string().into(), 200).to_string())?;
    Ok(Kept::Text(f.file_descriptor_proto().clone()))
}

/// What a file declares, without what one compiler says and another does not.
fn declares(f: &FileDescriptorProto) -> (String, Vec<DescriptorProto>, Vec<EnumDescriptorProto>) {
    fn plain(m: &mut DescriptorProto) {
        m.field.iter_mut().for_each(|f| f.json_name = None);
        m.nested_type.iter_mut().for_each(plain);
    }
    let mut all = f.message_type.clone();
    all.iter_mut().for_each(plain);
    (f.package().to_string(), all, f.enum_type.clone())
}

/// Whether the file of a message is the one a registry has.
pub fn same_messages(m: &MessageDescriptor, own: &str, theirs: &str) -> bool {
    match kept(theirs) {
        Ok(Kept::Made(f)) => declares(&f) == declares(m.parent_file().file_descriptor_proto()),
        Ok(Kept::Text(f)) => {
            matches!(kept(own), Ok(Kept::Text(own)) if declares(&own) == declares(&f))
        }
        Err(_) => false,
    }
}

/// Whether a `.proto` has a message of this whole name.
pub fn has_message(text: &str, name: &str) -> bool {
    let Ok(Kept::Text(f) | Kept::Made(f)) = kept(text) else {
        return false;
    };
    let own = match f.package() {
        "" => Some(name),
        p => name.strip_prefix(p).and_then(|n| n.strip_prefix('.')),
    };
    let mut all = &f.message_type;
    for part in own.unwrap_or("").split('.') {
        match all.iter().find(|m| m.name() == part) {
            Some(m) => all = &m.nested_type,
            None => return false,
        }
    }
    true
}

/// The whole name of a message of a `.proto`, by the steps to it.
pub fn at_steps(text: &str, steps: &[usize]) -> Result<String, String> {
    let (Kept::Text(f) | Kept::Made(f)) = kept(text)?;
    let mut name = f.package().to_string();
    let mut all = &f.message_type;
    for i in steps {
        let m = all
            .get(*i)
            .ok_or("it says a message that its schema does not have")?;
        if !name.is_empty() {
            name.push('.');
        }
        name.push_str(m.name());
        all = &m.nested_type;
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stands_before_a_value_of_a_registry() {
        assert_eq!(head(&[0, 0, 0, 1, 2, 9]), Some((258, &[9][..])));
        assert_eq!(head(&[0, 0, 0, 1]), None);
        assert_eq!(head(&[1, 0, 0, 1, 2, 9]), None);
        // The first message; the second in the first.
        assert_eq!(steps(&[0, 9]), Some((vec![0], &[9][..])));
        assert_eq!(steps(&[4, 0, 2, 9]), Some((vec![0, 1], &[9][..])));
        assert_eq!(steps(&[4, 0]), None);
        let text = "syntax = \"proto3\"; package a.b; message M { message N {} message O {} }";
        assert_eq!(at_steps(text, &[0, 1]).unwrap(), "a.b.M.O");
        assert!(at_steps(text, &[1]).is_err());
        let text = "syntax = \"proto3\"; package a.b; message M { N n = 1; message N {} }";
        let dir = std::env::temp_dir().join(format!("leash-coded-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("m.proto"), text).unwrap();
        let read = crate::proto::read("m.proto", &dir, &dir).unwrap();
        let (m, own) = read
            .message_at(&read.document(), "/components/schemas/M")
            .unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(own, text);
        assert!(same_messages(&m, &own, &format!("// a note\n{text}")));
        assert!(!same_messages(&m, &own, &text.replace("n = 1", "n = 2")));
        // As a compiler writes it.
        use base64::Engine as _;
        let made = m.parent_file().file_descriptor_proto().encode_to_vec();
        let made = base64::engine::general_purpose::STANDARD.encode(made);
        assert!(same_messages(&m, &own, &made));
        assert_eq!(at_steps(&made, &[0, 0]).unwrap(), "a.b.M.N");
        assert!(has_message(text, "a.b.M.N") && has_message(&made, "a.b.M"));
        assert!(!has_message(text, "a.b.O") && !has_message(text, "M"));
    }

    #[test]
    fn a_message_says_what_it_holds() {
        for (kind, is) in [
            ("application/avro", Some(Sort::Avro)),
            ("avro/binary", Some(Sort::Avro)),
            ("application/vnd.apache.avro; x=1", Some(Sort::Avro)),
            ("application/x-protobuf", Some(Sort::Protobuf)),
            ("application/vnd.google.protobuf", Some(Sort::Protobuf)),
            ("application/cloudevents+avro", None),
            ("application/json", None),
            ("", None),
        ] {
            assert_eq!(Sort::of_content(kind), is, "{kind}");
        }
    }
}
