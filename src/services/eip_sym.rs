//! The simulated Logix controller's symbol table: the tags a tag-list upload finds.
//!
//! Logix clients such as pycomm3 upload the controller's tags before they read anything,
//! with the Symbol object (class 0x6B) Get Instance Attribute List service, then fetch
//! each structure's layout from the Template object (class 0x6C). This module builds that
//! table from the configured `cip_tag` names: `Pump_Run` is a controller tag,
//! `Program:Main.Tank_Level` a tag of program `Main`, and `Batch.ID` makes a controller
//! tag `Batch` whose type is a structure (a UDT) with a member `ID`. Names with array
//! indexes are still served by name, but left out of the list.

use std::collections::HashMap;

use serde_json::Value;

use super::eip::{CipType, STRING_HANDLE, STRUCT, cip_type, decode_value, encode_value};
use crate::model::{DataType, TagDef};

/// The Symbol object.
pub const SYMBOL_CLASS: u8 = 0x6B;
/// The Template object.
pub const TEMPLATE_CLASS: u8 = 0x6C;
/// Bytes a STRING takes in a controller: LEN (DINT), DATA (SINT[82]) and 2 bytes of padding.
pub const STRING_SIZE: usize = 88;
/// Logix's built-in STRING template (its instance and its structure handle).
const STRING_TEMPLATE: u16 = STRING_HANDLE;
/// Bit 15 of a symbol or member type: a structure, its template instance in bits 0-11.
const STRUCT_BIT: u16 = 0x8000;
/// The symbol type Logix gives a program.
const PROGRAM_TYPE: u16 = 0x1068;
/// Software control bit that marks a base tag (not an alias).
const BASE_TAG: u32 = 1 << 26;
/// Keep each list or template reply under this many bytes, so it fits a 504-byte connection.
const CHUNK: usize = 400;
/// CIP general status: more data than fits in this reply (ask again from where it stopped).
pub const PARTIAL: u8 = 0x06;
/// CIP general status: attribute not supported.
const NO_ATTRIBUTE: u8 = 0x14;

#[derive(Clone, Copy, Debug)]
enum MemberKind {
    /// A Cowpoke tag (by index).
    Tag(usize),
    /// A nested structure (by template instance).
    Struct(u16),
    /// A plain atomic member with no tag behind it (inside STRING): type code, array length.
    Raw(u16, u16),
}

#[derive(Debug)]
struct Member {
    name: String,
    kind: MemberKind,
    offset: u32,
}

#[derive(Debug)]
struct Template {
    handle: u16,
    name: String,
    members: Vec<Member>,
    size: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SymKind {
    Tag(usize),
    Struct(u16),
    Program,
}

#[derive(Debug)]
struct Symbol {
    instance: u32,
    /// The program it belongs to (lowercase), or None for controller scope.
    program: Option<String>,
    /// The name as listed: `Pump_Run`, `Program:Main`, or `Tank_Level` inside a program.
    name: String,
    /// The full Logix name, lowercase: `program:main.tank_level`.
    full: String,
    kind: SymKind,
}

/// What a tag name resolves to on the simulated controller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Tag(usize),
    Struct(u16),
}

/// A tree of name segments: a tag, or a structure of named members.
enum Node {
    Leaf(usize),
    Branch(Vec<(String, String, Node)>), // (lowercase, as written, node)
}

impl Node {
    /// Insert `tag` at `path`. False when the name clashes with another tag's.
    fn insert(&mut self, path: &[&str], tag: usize) -> bool {
        let Node::Branch(kids) = self else { return false };
        let Some((first, rest)) = path.split_first() else { return false };
        let lc = first.to_ascii_lowercase();
        let pos = kids.iter().position(|(k, _, _)| *k == lc);
        if rest.is_empty() {
            if pos.is_some() {
                return false;
            }
            kids.push((lc, first.to_string(), Node::Leaf(tag)));
            return true;
        }
        let i = match pos {
            Some(i) => i,
            None => {
                kids.push((lc, first.to_string(), Node::Branch(vec![])));
                kids.len() - 1
            }
        };
        kids[i].2.insert(rest, tag)
    }
}

pub struct Symbols {
    symbols: Vec<Symbol>,
    templates: HashMap<u16, Template>,
    /// Full lowercase name of each structure tag (and member) → its template.
    structs: HashMap<String, u16>,
}

/// The type word of a member or symbol and the bytes it takes.
fn type_of(tags: &[TagDef], templates: &HashMap<u16, Template>, k: MemberKind) -> (u16, u16, u32) {
    match k {
        MemberKind::Tag(i) => match tags[i].datatype {
            DataType::String => (0, STRUCT_BIT | STRING_TEMPLATE, STRING_SIZE as u32),
            dt => (0, cip_type(dt).code, atomic_size(cip_type(dt).code)),
        },
        MemberKind::Struct(t) => (0, STRUCT_BIT | t, templates[&t].size),
        MemberKind::Raw(code, n) => (n, code, atomic_size(code) * n.max(1) as u32),
    }
}

/// Template definition size (attribute 4) in 32-bit words, for `len` definition bytes.
fn definition_words(len: usize) -> u32 {
    (len as u32 + 20).div_ceil(4)
}

fn atomic_size(code: u16) -> u32 {
    match code {
        0xC1 | 0xC2 | 0xC6 => 1,
        0xC3 | 0xC7 => 2,
        0xC5 | 0xC9 | 0xCB => 8,
        _ => 4,
    }
}

/// A 16-bit structure handle for a template name (anything but STRING's).
fn handle_for(name: &str) -> u16 {
    let mut h: u16 = 0x1D0F;
    for b in name.bytes() {
        h = h.rotate_left(5) ^ b as u16;
    }
    if h == STRING_HANDLE { h ^ 1 } else { h }
}

/// A Logix-style name segment: letters, digits and _, not starting with a digit.
fn plain(seg: &str) -> bool {
    !seg.is_empty()
        && !seg.starts_with(|c: char| c.is_ascii_digit())
        && seg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Symbols {
    /// Build the table from the tags and their Logix names.
    pub fn new(tags: &[TagDef], names: impl Fn(&TagDef) -> String) -> Self {
        let mut controller = Node::Branch(vec![]);
        let mut programs: Vec<(String, String, Node)> = vec![];
        for (i, t) in tags.iter().enumerate() {
            let name = names(t);
            let mut segs: Vec<&str> = name.split('.').collect();
            let root = match segs[0].strip_prefix("Program:").or_else(|| {
                segs[0].get(..8).filter(|p| p.eq_ignore_ascii_case("program:")).map(|_| &segs[0][8..])
            }) {
                Some(prog) => {
                    if !plain(prog) {
                        continue;
                    }
                    segs.remove(0);
                    let lc = prog.to_ascii_lowercase();
                    let j = match programs.iter().position(|(k, _, _)| *k == lc) {
                        Some(j) => j,
                        None => {
                            programs.push((lc, prog.to_string(), Node::Branch(vec![])));
                            programs.len() - 1
                        }
                    };
                    &mut programs[j].2
                }
                None => &mut controller,
            };
            if segs.is_empty() || !segs.iter().all(|s| plain(s)) {
                continue;
            }
            root.insert(&segs, i);
        }

        let mut s = Symbols { symbols: vec![], templates: HashMap::new(), structs: HashMap::new() };
        s.templates.insert(
            STRING_TEMPLATE,
            Template {
                handle: STRING_HANDLE,
                name: "ASCIISTRING82".into(),
                members: vec![
                    Member { name: "LEN".into(), kind: MemberKind::Raw(0xC4, 0), offset: 0 },
                    Member { name: "DATA".into(), kind: MemberKind::Raw(0xC2, 82), offset: 4 },
                ],
                size: STRING_SIZE as u32,
            },
        );
        let mut next_template = 0x100u16;
        let mut next_instance = 1u32;
        let scopes: Vec<(Option<String>, Option<String>, Node)> = std::iter::once((None, None, controller))
            .chain(programs.into_iter().map(|(lc, disp, n)| (Some(lc), Some(disp), n)))
            .collect();
        // Programs are listed among the controller's symbols, as Logix does.
        let mut prog_symbols = vec![];
        for (lc, disp, _) in &scopes {
            if let (Some(lc), Some(disp)) = (lc, disp) {
                prog_symbols.push(Symbol {
                    instance: 0,
                    program: None,
                    name: format!("Program:{disp}"),
                    full: format!("program:{lc}"),
                    kind: SymKind::Program,
                });
            }
        }
        for (lc, _, node) in scopes {
            let Node::Branch(kids) = node else { continue };
            let prefix = lc.as_ref().map(|p| format!("program:{p}.")).unwrap_or_default();
            for (klc, disp, kid) in kids {
                let full = format!("{prefix}{klc}");
                let kind = match kid {
                    Node::Leaf(i) => SymKind::Tag(i),
                    Node::Branch(members) => {
                        SymKind::Struct(s.add_template(tags, &full, &disp, members, &mut next_template))
                    }
                };
                s.symbols.push(Symbol { instance: next_instance, program: lc.clone(), name: disp, full, kind });
                next_instance += 1;
            }
            if lc.is_none() {
                for mut p in prog_symbols.drain(..) {
                    p.instance = next_instance;
                    next_instance += 1;
                    s.symbols.push(p);
                }
            }
        }
        s
    }

    /// Make a template for a structure tag (members first), returning its instance.
    fn add_template(
        &mut self,
        tags: &[TagDef],
        full: &str,
        disp: &str,
        members: Vec<(String, String, Node)>,
        next: &mut u16,
    ) -> u16 {
        let mut out = vec![];
        let mut offset = 0u32;
        for (mlc, mdisp, node) in members {
            let kind = match node {
                Node::Leaf(i) => MemberKind::Tag(i),
                Node::Branch(inner) => MemberKind::Struct(self.add_template(
                    tags,
                    &format!("{full}.{mlc}"),
                    &format!("{disp}_{mdisp}"),
                    inner,
                    next,
                )),
            };
            let (_, _, size) = type_of(tags, &self.templates, kind);
            let align = match kind {
                MemberKind::Tag(_) | MemberKind::Raw(..) => size.min(8),
                MemberKind::Struct(_) => 4,
            }
            .max(1);
            offset = offset.div_ceil(align) * align;
            out.push(Member { name: mdisp, kind, offset });
            offset += size;
        }
        let id = *next;
        *next += 1;
        let name: String = format!("{disp}_Type").chars().take(40).collect();
        self.templates.insert(
            id,
            Template { handle: handle_for(&name), name, members: out, size: offset.div_ceil(4).max(1) * 4 },
        );
        self.structs.insert(full.to_string(), id);
        id
    }

    /// The full lowercase name of symbol `instance` in a scope ("" for the controller,
    /// `program:main` for a program).
    pub fn instance_name(&self, scope: &str, instance: u32) -> Option<String> {
        let scope = scope.to_ascii_lowercase();
        let program = scope.strip_prefix("program:");
        if !scope.is_empty() && program.is_none() {
            return None;
        }
        self.symbols
            .iter()
            .find(|s| s.instance == instance && s.program.as_deref() == program)
            .map(|s| s.full.clone())
    }

    /// The structure template behind a full lowercase name, if it names a structure.
    pub fn structure(&self, full: &str) -> Option<u16> {
        self.structs.get(full).copied()
    }

    /// The wire type of a structure: STRUCT and its handle.
    pub fn struct_type(&self, t: u16) -> CipType {
        CipType { code: STRUCT, handle: Some(self.templates[&t].handle) }
    }

    /// A structure's bytes, from the current tag values.
    pub fn encode_struct(&self, t: u16, tags: &[TagDef], value: &dyn Fn(usize) -> Value) -> Vec<u8> {
        let tpl = &self.templates[&t];
        let mut buf = vec![0u8; tpl.size as usize];
        for m in &tpl.members {
            let bytes = match m.kind {
                MemberKind::Tag(i) => {
                    let ty = cip_type(tags[i].datatype);
                    encode_value(ty, &value(i))
                        .or_else(|_| encode_value(ty, &crate::tags::zero(tags[i].datatype)))
                        .unwrap_or_default()
                }
                MemberKind::Struct(inner) => self.encode_struct(inner, tags, value),
                MemberKind::Raw(..) => continue,
            };
            let at = m.offset as usize;
            let end = (at + bytes.len()).min(buf.len());
            buf[at..end].copy_from_slice(&bytes[..end - at]);
        }
        buf
    }

    /// Split a structure's bytes into tag values: (tag index, value).
    pub fn decode_struct(&self, t: u16, tags: &[TagDef], b: &[u8]) -> Result<Vec<(usize, Value)>, String> {
        let tpl = &self.templates[&t];
        if b.len() < tpl.size as usize {
            return Err("short structure".into());
        }
        let mut out = vec![];
        for m in &tpl.members {
            let at = &b[m.offset as usize..];
            match m.kind {
                MemberKind::Tag(i) => out.push((i, decode_value(cip_type(tags[i].datatype), at)?)),
                MemberKind::Struct(inner) => out.extend(self.decode_struct(inner, tags, at)?),
                MemberKind::Raw(..) => {}
            }
        }
        Ok(out)
    }

    /// Symbol object Get Instance Attribute List: symbols of `scope` from `start` on, with
    /// the requested attributes. Returns (status, data).
    pub fn list(&self, tags: &[TagDef], scope: &str, start: u32, req: &[u8]) -> (u8, Vec<u8>) {
        let scope = scope.to_ascii_lowercase();
        let program = scope.strip_prefix("program:");
        let Some(n) = req.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize) else {
            return (0x13, vec![]);
        };
        let attrs: Vec<u16> =
            (0..n).filter_map(|i| req.get(2 + 2 * i..4 + 2 * i).map(|b| u16::from_le_bytes([b[0], b[1]]))).collect();
        if attrs.len() != n {
            return (0x13, vec![]);
        }
        let mut out = vec![];
        let mut syms: Vec<&Symbol> =
            self.symbols.iter().filter(|s| s.instance >= start && s.program.as_deref() == program).collect();
        syms.sort_by_key(|s| s.instance);
        for s in syms {
            let mut e = s.instance.to_le_bytes().to_vec();
            let (ty, size, writable) = match s.kind {
                SymKind::Tag(i) => {
                    let (_, ty, size) = type_of(tags, &self.templates, MemberKind::Tag(i));
                    (ty, size, tags[i].writable)
                }
                SymKind::Struct(t) => (STRUCT_BIT | t, self.templates[&t].size, true),
                SymKind::Program => (PROGRAM_TYPE, 0, false),
            };
            for a in &attrs {
                match a {
                    1 => {
                        e.extend_from_slice(&(s.name.len() as u16).to_le_bytes());
                        e.extend_from_slice(s.name.as_bytes());
                    }
                    2 => e.extend_from_slice(&ty.to_le_bytes()),
                    3 => e.extend_from_slice(&0u32.to_le_bytes()),
                    5 => e.extend_from_slice(&s.instance.to_le_bytes()),
                    6 => e.extend_from_slice(&BASE_TAG.to_le_bytes()),
                    7 => e.extend_from_slice(&(size as u16).to_le_bytes()),
                    8 => e.extend_from_slice(&[0; 12]),
                    10 => e.push(if writable { 0 } else { 2 }), // read/write, read only
                    _ => return (NO_ATTRIBUTE, vec![]),
                }
            }
            if !out.is_empty() && out.len() + e.len() > CHUNK {
                return (PARTIAL, out);
            }
            out.extend(e);
        }
        (0, out)
    }

    fn template_definition(&self, tags: &[TagDef], tpl: &Template) -> Vec<u8> {
        let mut d = vec![];
        for m in &tpl.members {
            let (info, ty, _) = type_of(tags, &self.templates, m.kind);
            d.extend_from_slice(&info.to_le_bytes());
            d.extend_from_slice(&ty.to_le_bytes());
            d.extend_from_slice(&m.offset.to_le_bytes());
        }
        d.extend_from_slice(tpl.name.as_bytes());
        d.extend_from_slice(b";n\0");
        for m in &tpl.members {
            d.extend_from_slice(m.name.as_bytes());
            d.push(0);
        }
        // Pad to what clients compute from the definition size (attribute 4): pylogix
        // reads (size * 4 - 23) rounded up to 4 bytes and keeps asking until it has them.
        d.resize(definition_words(d.len()) as usize * 4 - 20, 0);
        d
    }

    /// Template object Get Attribute List. None when there is no such template.
    pub fn template_attributes(&self, tags: &[TagDef], t: u16, req: &[u8]) -> Option<Vec<u8>> {
        let tpl = self.templates.get(&t)?;
        let n = req.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(0);
        let mut out = (n as u16).to_le_bytes().to_vec();
        for i in 0..n {
            let Some(a) = req.get(2 + 2 * i..4 + 2 * i).map(|b| u16::from_le_bytes([b[0], b[1]])) else { break };
            out.extend_from_slice(&a.to_le_bytes());
            match a {
                1 => {
                    out.extend_from_slice(&[0, 0]);
                    out.extend_from_slice(&tpl.handle.to_le_bytes());
                }
                2 => {
                    out.extend_from_slice(&[0, 0]);
                    out.extend_from_slice(&(tpl.members.len() as u16).to_le_bytes());
                }
                3 => {
                    // Structure size in 32-bit words.
                    out.extend_from_slice(&[0, 0]);
                    out.extend_from_slice(&tpl.size.div_ceil(4).to_le_bytes());
                }
                4 => {
                    let words = definition_words(self.template_definition(tags, tpl).len());
                    out.extend_from_slice(&[0, 0]);
                    out.extend_from_slice(&words.to_le_bytes());
                }
                5 => {
                    out.extend_from_slice(&[0, 0]);
                    out.extend_from_slice(&tpl.size.to_le_bytes());
                }
                _ => out.extend_from_slice(&(NO_ATTRIBUTE as u16).to_le_bytes()),
            }
        }
        Some(out)
    }

    /// Template object Read: part of the definition from `offset`. Returns (status, data).
    pub fn template_read(&self, tags: &[TagDef], t: u16, req: &[u8]) -> Option<(u8, Vec<u8>)> {
        let tpl = self.templates.get(&t)?;
        let def = self.template_definition(tags, tpl);
        let (Some(off), Some(len)) = (
            req.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize),
            req.get(4..6).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize),
        ) else {
            return Some((0x13, vec![]));
        };
        // Like a controller: success once the requested bytes (or the rest) are sent,
        // "partial" when the reply had to stop short of them.
        let start = off.min(def.len());
        let want = (start + len).min(def.len());
        let end = want.min(start + CHUNK);
        Some((if end < want { PARTIAL } else { 0 }, def[start..end].to_vec()))
    }

    /// The tag or structure a full lowercase name resolves to.
    pub fn resolve(&self, by_name: &HashMap<String, usize>, full: &str) -> Option<Target> {
        by_name.get(full).map(|&i| Target::Tag(i)).or_else(|| self.structure(full).map(Target::Struct))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags() -> Vec<TagDef> {
        let def: crate::model::ServiceDef = serde_yaml::from_str(
            "id: s\nkind: eip\nmode: server\ntags:\n\
             - { name: a, datatype: float32, cip_tag: Program:Main.Tank_Level }\n\
             - { name: b, datatype: bool, cip_tag: Pump_Run }\n\
             - { name: c, datatype: string, cip_tag: Batch.ID }\n\
             - { name: d, datatype: int32, cip_tag: Batch.Count }\n\
             - { name: e, datatype: int32, cip_tag: 'Arr[3]' }\n",
        )
        .unwrap();
        def.tags
    }

    #[test]
    fn builds_scopes_structs_and_programs() {
        let t = tags();
        let s = Symbols::new(&t, |t| t.cip_tag.clone().unwrap_or(t.name.clone()));
        let names: Vec<_> = s.symbols.iter().map(|s| (s.program.clone(), s.name.clone())).collect();
        assert_eq!(
            names,
            vec![
                (None, "Pump_Run".into()),
                (None, "Batch".into()),
                (None, "Program:Main".into()),
                (Some("main".into()), "Tank_Level".into()),
            ]
        );
        let b = s.structure("batch").unwrap();
        let tpl = &s.templates[&b];
        assert_eq!(tpl.members[0].offset, 0);
        assert_eq!(tpl.members[1].offset, STRING_SIZE as u32);
        assert_eq!(tpl.size, STRING_SIZE as u32 + 4);
        assert_eq!(s.instance_name("Program:Main", 4).as_deref(), Some("program:main.tank_level"));
        assert_eq!(s.instance_name("", 2).as_deref(), Some("batch"));
        // The whole list fits one reply, ending with success.
        let (st, d) = s.list(&t, "", 0, &[2, 0, 1, 0, 2, 0]);
        assert_eq!(st, 0);
        assert_eq!(&d[..4], &1u32.to_le_bytes());
    }

    #[test]
    fn struct_bytes_round_trip() {
        let t = tags();
        let s = Symbols::new(&t, |t| t.cip_tag.clone().unwrap_or(t.name.clone()));
        let b = s.structure("batch").unwrap();
        let vals = |i: usize| if i == 2 { Value::from("B-7") } else { Value::from(9) };
        let bytes = s.encode_struct(b, &t, &vals);
        let back = s.decode_struct(b, &t, &bytes).unwrap();
        assert_eq!(back, vec![(2, Value::from("B-7")), (3, Value::from(9))]);
    }
}
