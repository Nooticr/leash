//! What a `.proto` says, as a document of the kind an HTTP service has
//! (OpenAPI): `leash tools add --from proto` writes tools and types of it, and
//! `type Order from "orders.proto#shop.v1.Order"` reads one, as from any
//! other schema.

use super::*;
use prost_reflect::{EnumDescriptor, FileDescriptor};
use serde_json::{json, Map};
use std::collections::HashMap;

/// The methods of a path of this document: one, a call.
pub const RPC: &str = "rpc";

/// The comments of a file, by the place of what they are of.
type Says = HashMap<Vec<i32>, String>;

#[derive(Default)]
struct Doc {
    /// The name each message and each set of words has in it.
    keys: HashMap<String, String>,
    shapes: Map<String, Value>,
    says: HashMap<String, Says>,
}

impl Read {
    /// Everything the file says, with what it needs of those it imports.
    pub fn document(&self) -> Value {
        let mut d = Doc::default();
        // The file's own come first, and have the shortest names.
        let file = self.pool.get_file_by_name(&self.main);
        if let Some(f) = &file {
            f.messages().for_each(|m| d.with(&m));
            f.enums().for_each(|e| {
                d.words(&e);
            });
        }
        let calls = self.methods();
        let mut names: HashMap<String, usize> = HashMap::new();
        for m in &calls {
            *names.entry(m.name().to_string()).or_default() += 1;
        }
        let mut paths = Map::new();
        for m in &calls {
            let service = m.parent_service();
            let own = service.name().to_string();
            let mut op = d.call(m);
            op["operationId"] = match names[m.name()] {
                1 => m.name().into(),
                _ => format!("{own}_{}", m.name()).into(),
            };
            op["tags"] = json!([own, service.full_name()]);
            paths.insert(path_of(m), json!({ RPC: op }));
        }
        let services: Vec<_> = (calls.iter().map(|m| m.parent_service())).collect();
        let first = services.first();
        let title = first.map(|s| s.name().to_string()).or(file
            .as_ref()
            .map(|f| f.package_name().replace(['.', '_'], " ")));
        let mut out = json!({
            "openapi": "3.1.0", RPC: true,
            "info": {"title": title.unwrap_or_default(), "version": first.map_or("", |s| s.package_name())},
            "paths": paths,
            "components": {"schemas": d.shapes},
        });
        // Google's say where they are.
        let host = first.and_then(|s| {
            let all = s.options();
            let v = extension(&all, "google.api.default_host")?;
            v.as_str().map(str::to_string)
        });
        if let Some(h) = host {
            let port = if h.contains(':') { "" } else { ":443" };
            out["servers"] = json!([{"url": format!("https://{h}{port}")}]);
        }
        out
    }

    /// The message at a place of the document, and the text of its file.
    pub fn message_at(&self, doc: &Value, place: &str) -> Option<(MessageDescriptor, String)> {
        let name = doc.pointer(place)?["x-name"].as_str()?;
        let m = self.pool.get_message_by_name(name)?;
        let file = m.parent_file().name().to_string();
        let text = self.files.iter().find(|(p, _)| p.ends_with(&file));
        let text = text.map(|(_, t)| t.clone()).unwrap_or_default();
        Some((m, text))
    }

    /// Where the document has the message or the words a program names:
    /// `shop.v1.Order`, `Order`, `Order.Line`.
    pub fn place(&self, doc: &Value, name: &str) -> Result<String, String> {
        let all = doc["components"]["schemas"].as_object();
        let all: Vec<(&String, &str)> = (all.into_iter().flatten())
            .map(|(k, v)| (k, v["x-name"].as_str().unwrap_or("")))
            .collect();
        let name = name.trim_start_matches('/');
        let of = |is: &dyn Fn(&str) -> bool| {
            let found: Vec<_> = all.iter().filter(|(_, n)| is(n)).collect();
            match found[..] {
                [(k, _)] => Some(format!("/components/schemas/{k}")),
                _ => None,
            }
        };
        let tail = format!(".{name}");
        if let Some(at) = of(&|n| n == name).or_else(|| of(&|n| n.ends_with(&tail))) {
            return Ok(at);
        }
        let names = || all.iter().map(|(_, n)| *n);
        let last = names().map(|n| n.rsplit('.').next().unwrap_or(n));
        let near = match name {
            "" => String::new(),
            _ => crate::check::near(name, names().chain(last)),
        };
        let some: Vec<&str> = names().take(12).collect();
        let more = if all.len() > 12 { ", …" } else { "" };
        let same: Vec<&str> = names().filter(|n| n.ends_with(&tail)).collect();
        Err(match (name, some.is_empty()) {
            (_, true) => "it has no `message`".into(),
            ("", _) => format!(
                "it has several messages: say which after a `#`, `\"{}#{}\"`. It has {}{more}",
                self.main.rsplit('/').next().unwrap_or(&self.main),
                some[0],
                some.join(", ")
            ),
            _ if same.len() > 1 => format!(
                "it has several of that name: say which with its package, {}",
                same.join(" or ")
            ),
            _ if near.is_empty() => {
                format!(
                    "it has no message `{name}`. It has {}{more}",
                    some.join(", ")
                )
            }
            _ => format!("it has no message `{name}`{near}"),
        })
    }
}

/// An option another file adds to those of the language itself.
fn extension(all: &DynamicMessage, name: &str) -> Option<prost_reflect::Value> {
    let found = all.extensions().find(|(e, _)| e.full_name() == name);
    found.map(|(_, v)| v.clone())
}

/// The names of the fields a call must be given, where the file says it in
/// the way Google's do.
fn behaves(f: &FieldDescriptor, what: i32) -> Option<bool> {
    let all = extension(&f.options(), "google.api.field_behavior")?;
    let all = all.as_list()?;
    Some(all.iter().any(|v| v.as_enum_number() == Some(what)))
}
const REQUIRED: i32 = 2;
const OUTPUT_ONLY: i32 = 3;

impl Doc {
    /// The comment over something, or the one beside it.
    fn said(&mut self, file: &FileDescriptor, path: &[i32]) -> Option<String> {
        let all = self.says.entry(file.name().to_string()).or_insert_with(|| {
            let info = file.file_descriptor_proto().source_code_info.as_ref();
            (info.iter().flat_map(|i| &i.location))
                .filter_map(|l| {
                    let own = |s: &Option<String>| s.clone().filter(|s| !s.trim().is_empty());
                    let said = own(&l.leading_comments).or(own(&l.trailing_comments))?;
                    // Notes to those who write the file, and to its linters.
                    let lines: Vec<&str> = (said.lines().map(str::trim))
                        .filter(|l| {
                            !["buf:lint", "(--", "--)", "TODO"]
                                .iter()
                                .any(|n| l.starts_with(n))
                        })
                        .collect();
                    Some((l.path.clone(), lines.join("\n")))
                })
                .collect()
        });
        all.get(path).cloned()
    }

    /// The name something has here: `Order`, `OrderLine` for a `Line` inside
    /// it, and with its package where two are called the same.
    fn key(&mut self, full: &str, package: &str) -> (String, bool) {
        if let Some(k) = self.keys.get(full) {
            return (k.clone(), false);
        }
        let own = full.strip_prefix(package).unwrap_or(full);
        let short = own.trim_start_matches('.').replace('.', "_");
        let mut parts = package.split('.').rev().filter(|p| {
            let v = p.trim_start_matches('v');
            !p.is_empty() && !v.starts_with(|c: char| c.is_ascii_digit())
        });
        let long = format!("{}_{short}", parts.next().unwrap_or("other"));
        let mut tries = [short.clone(), long]
            .into_iter()
            .chain((2..).map(|n| format!("{short}{n}")));
        let taken = |k: &String| self.shapes.contains_key(k);
        let key = tries.find(|k| !taken(k)).unwrap_or(short);
        self.keys.insert(full.into(), key.clone());
        self.shapes.insert(key.clone(), Value::Null);
        (key, true)
    }

    /// A message, and those that are inside it.
    fn with(&mut self, m: &MessageDescriptor) {
        self.record(m);
        for c in m.child_messages().filter(|c| !c.is_map_entry()) {
            self.with(&c);
        }
        for e in m.child_enums() {
            self.words(&e);
        }
    }

    fn at(key: &str) -> Value {
        json!({ "$ref": format!("#/components/schemas/{key}") })
    }

    fn words(&mut self, e: &EnumDescriptor) -> Value {
        let (key, new) = self.key(e.full_name(), e.package_name());
        if new {
            let all: Vec<String> = e.values().map(|v| v.name().to_string()).collect();
            let mut shape = json!({"type": "string", "enum": all, "x-name": e.full_name()});
            if let Some(says) = self.said(&e.parent_file(), e.path()) {
                shape["description"] = says.into();
            }
            self.shapes.insert(key.clone(), shape);
        }
        Self::at(&key)
    }

    fn record(&mut self, m: &MessageDescriptor) -> Value {
        let (key, new) = self.key(m.full_name(), m.package_name());
        if new {
            let mut shape = self.fields(m, false);
            shape["x-name"] = m.full_name().into();
            self.shapes.insert(key.clone(), shape);
        }
        Self::at(&key)
    }

    /// The fields of a message. What a call is given (`asked`) must say what
    /// has no way to be missing; a list may be left out, and is empty then.
    fn fields(&mut self, m: &MessageDescriptor, asked: bool) -> Value {
        let (mut all, mut must) = (Map::new(), vec![]);
        let marked = m.fields().any(|f| behaves(&f, REQUIRED).is_some());
        for f in m.fields() {
            let mut shape = self.field(&f);
            let own = self.said(&m.parent_file(), f.path());
            let bytes = matches!(f.kind(), Kind::Bytes) && !f.is_map();
            let says = match (own, bytes) {
                (Some(s), true) => Some(format!("{} In base64.", s.trim())),
                (None, true) => Some("In base64.".into()),
                (own, _) => own,
            };
            if let Some(says) = says {
                shape["description"] = says.into();
            }
            if asked && behaves(&f, OUTPUT_ONLY) == Some(true) {
                shape["readOnly"] = true.into();
            }
            let several = f.is_list() || f.is_map();
            let there = match asked {
                _ if f.is_required() => true,
                true if marked => behaves(&f, REQUIRED) == Some(true),
                true => !several && !f.supports_presence(),
                false => several || !f.supports_presence(),
            };
            if there {
                must.push(json!(f.name()));
            }
            all.insert(f.name().into(), shape);
        }
        let mut shape = json!({"type": "object", "properties": all, "required": must});
        if let Some(says) = self.said(&m.parent_file(), m.path()) {
            shape["description"] = says.into();
        }
        shape
    }

    fn field(&mut self, f: &FieldDescriptor) -> Value {
        if let (true, Kind::Message(entry)) = (f.is_map(), f.kind()) {
            let of = self.one(&entry.map_entry_value_field().kind());
            // (`{}` would be read as nothing said of it.)
            let of = if of == json!({}) {
                json!({"x-any": true})
            } else {
                of
            };
            return json!({"type": "object", "additionalProperties": of});
        }
        match f.is_list() {
            true => json!({"type": "array", "items": self.one(&f.kind())}),
            false => self.one(&f.kind()),
        }
    }

    fn one(&mut self, kind: &Kind) -> Value {
        match kind {
            Kind::Double | Kind::Float => json!({"type": "number"}),
            Kind::Bool => json!({"type": "boolean"}),
            Kind::String | Kind::Bytes => json!({"type": "string"}),
            Kind::Enum(e) => self.words(e),
            Kind::Message(m) => match known(m) {
                Some(Known::Time) => json!({"type": "string", "format": "date-time"}),
                Some(Known::Span | Known::Mask) => json!({"type": "string"}),
                Some(Known::One(k)) => {
                    let mut of = self.one(&k);
                    of["nullable"] = true.into();
                    of
                }
                Some(Known::List) => json!({"type": "array", "items": {}}),
                Some(Known::Any | Known::Struct | Known::Empty) => json!({}),
                None => self.record(m),
            },
            _ => json!({"type": "integer"}),
        }
    }

    /// One call, as a request of the document.
    fn call(&mut self, m: &MethodDescriptor) -> Value {
        let mut op = json!({});
        if let Some(says) = self.said(&m.parent_file(), m.path()) {
            op["summary"] = says.into();
        }
        let set = m.options();
        let of = |name: &str| set.get_field_by_name(name).map(|v| v.into_owned());
        if of("deprecated").and_then(|v| v.as_bool()) == Some(true) {
            op["deprecated"] = true.into();
        }
        // `NO_SIDE_EFFECTS`, or what an HTTP gateway asks by a GET.
        let quiet = of("idempotency_level").and_then(|v| v.as_enum_number()) == Some(1);
        let gets = extension(&set, "google.api.http")
            .and_then(|v| Some(v.as_message()?.has_field_by_name("get")));
        if quiet || gets == Some(true) {
            op["x-reads"] = true.into();
        }
        let (takes, gives) = (m.input(), m.output());
        let whole = |d: &mut Doc, m: &MessageDescriptor| d.one(&Kind::Message(m.clone()));
        let empty = |m: &MessageDescriptor| matches!(known(m), Some(Known::Empty));
        let asked = match m.is_client_streaming() {
            true => Some(json!({"type": "array", "items": whole(self, &takes)})),
            false if empty(&takes) || takes.fields().len() == 0 => None,
            false if known(&takes).is_some() => Some(whole(self, &takes)),
            false => {
                let mut shape = self.fields(&takes, true);
                // What it says of itself is said of the call.
                shape.as_object_mut().map(|s| s.remove("description"));
                Some(shape)
            }
        };
        let json_of = |shape: Value| json!({"application/json": {"schema": shape}});
        if let Some(shape) = asked {
            op["requestBody"] = json!({"required": true, "content": json_of(shape)});
        }
        let answers = match m.is_server_streaming() {
            true => Some(json!({"type": "array", "items": whole(self, &gives)})),
            false if empty(&gives) => None,
            false => Some(whole(self, &gives)),
        };
        op["responses"] = match answers {
            Some(shape) => json!({"200": {"content": json_of(shape)}}),
            None => json!({"204": {}}),
        };
        op
    }
}
