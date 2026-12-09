//! EtherNet/IP (CIP explicit messaging) for Allen-Bradley Logix controllers.
//!
//! Client: reads and writes Logix tags by symbolic name (`Program:Main.Level`) with the
//! Read Tag (0x4C) and Write Tag (0x4D) services, routed through the backplane to `slot`
//! with Unconnected Send. Server: a simulated Logix controller answering the same
//! requests (direct, via Unconnected Send, batched in a Multiple Service Packet, or over
//! a Forward Open connection with SendUnitData) from the tag values, plus ListIdentity,
//! the Identity object, the controller name and a tag list upload (Symbol and Template
//! objects, see [`super::eip_sym`]) so Logix drivers such as pycomm3 and pylogix connect.
//!
//! Not covered: arrays beyond one element, and in the client: connected messaging, UDTs
//! other than STRING, and tag browsing.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, anyhow, bail};
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::manager::Ctx;
use crate::model::{DataType, Mode, ServiceDef, TagDef};
use crate::services::eip_sym::{STRING_SIZE, SYMBOL_CLASS, Symbols, TEMPLATE_CLASS, Target};
use crate::tags::{Origin, Quality, TagStore, coerce_tag};

// ------------------------------------------------------------------ CIP types

pub const BOOL: u16 = 0xC1;
pub const SINT: u16 = 0xC2;
pub const INT: u16 = 0xC3;
pub const DINT: u16 = 0xC4;
pub const LINT: u16 = 0xC5;
pub const USINT: u16 = 0xC6;
pub const UINT: u16 = 0xC7;
pub const UDINT: u16 = 0xC8;
pub const ULINT: u16 = 0xC9;
pub const REAL: u16 = 0xCA;
pub const LREAL: u16 = 0xCB;
/// Structures: the type is 0x02A0 followed by a structure handle.
pub const STRUCT: u16 = 0x02A0;
/// The structure handle of Logix's built-in STRING (LEN: DINT, DATA: SINT[82]).
pub const STRING_HANDLE: u16 = 0x0FCE;
const STRING_MAX: usize = 82;

/// A CIP type as it travels on the wire: the code, plus a structure handle for structs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CipType {
    pub code: u16,
    pub handle: Option<u16>,
}

pub fn cip_type(dt: DataType) -> CipType {
    let code = match dt {
        DataType::Bool => BOOL,
        DataType::Int16 => INT,
        DataType::Uint16 => UINT,
        DataType::Int32 => DINT,
        DataType::Uint32 => UDINT,
        DataType::Int64 => LINT,
        DataType::Uint64 => ULINT,
        DataType::Float32 => REAL,
        DataType::Float64 => LREAL,
        DataType::String => {
            return CipType { code: STRUCT, handle: Some(STRING_HANDLE) };
        }
    };
    CipType { code, handle: None }
}

/// Encode a value as `ty`.
pub fn encode_value(ty: CipType, v: &Value) -> Result<Vec<u8>, String> {
    let f = || match v {
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64().ok_or("not a number".to_string()),
        Value::String(s) => s.trim().parse::<f64>().map_err(|_| format!("`{s}` is not a number")),
        _ => Err("expected a number".to_string()),
    };
    let i = || -> Result<i128, String> {
        match v {
            Value::Number(n) if n.is_i64() => Ok(n.as_i64().unwrap() as i128),
            Value::Number(n) if n.is_u64() => Ok(n.as_u64().unwrap() as i128),
            _ => Ok(f()?.round() as i128),
        }
    };
    Ok(match ty.code {
        BOOL => vec![if f()? != 0.0 { 1 } else { 0 }],
        SINT => (i()? as i8).to_le_bytes().to_vec(),
        USINT => (i()? as u8).to_le_bytes().to_vec(),
        INT => (i()? as i16).to_le_bytes().to_vec(),
        UINT => (i()? as u16).to_le_bytes().to_vec(),
        DINT => (i()? as i32).to_le_bytes().to_vec(),
        UDINT => (i()? as u32).to_le_bytes().to_vec(),
        LINT => (i()? as i64).to_le_bytes().to_vec(),
        ULINT => (i()? as u64).to_le_bytes().to_vec(),
        REAL => (f()? as f32).to_le_bytes().to_vec(),
        LREAL => f()?.to_le_bytes().to_vec(),
        STRUCT if ty.handle == Some(STRING_HANDLE) => {
            let s = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let b = s.as_bytes();
            if b.len() > STRING_MAX {
                return Err(format!("Logix strings hold {STRING_MAX} characters"));
            }
            let mut out = (b.len() as i32).to_le_bytes().to_vec();
            out.extend_from_slice(b);
            out.resize(4 + STRING_MAX, 0);
            out
        }
        c => return Err(format!("type 0x{c:04X} isn't supported")),
    })
}

/// Decode one element of `ty` from `b`.
pub fn decode_value(ty: CipType, b: &[u8]) -> Result<Value, String> {
    fn arr<const N: usize>(b: &[u8]) -> Result<[u8; N], String> {
        b.get(..N)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| "short data".to_string())
    }
    Ok(match ty.code {
        BOOL => json!(arr::<1>(b)?[0] != 0),
        SINT => json!(i8::from_le_bytes(arr(b)?)),
        USINT => json!(u8::from_le_bytes(arr(b)?)),
        INT => json!(i16::from_le_bytes(arr(b)?)),
        UINT => json!(u16::from_le_bytes(arr(b)?)),
        DINT => json!(i32::from_le_bytes(arr(b)?)),
        UDINT => json!(u32::from_le_bytes(arr(b)?)),
        LINT => json!(i64::from_le_bytes(arr(b)?)),
        ULINT => json!(u64::from_le_bytes(arr(b)?)),
        REAL => json!(f32::from_le_bytes(arr(b)?) as f64),
        LREAL => json!(f64::from_le_bytes(arr(b)?)),
        STRUCT if ty.handle == Some(STRING_HANDLE) => {
            let n = i32::from_le_bytes(arr(b)?).clamp(0, STRING_MAX as i32) as usize;
            let data = b.get(4..4 + n).ok_or("short string")?;
            json!(String::from_utf8_lossy(data))
        }
        c => return Err(format!("type 0x{c:04X} isn't supported")),
    })
}

// ------------------------------------------------------------------ tag paths

/// Encode a symbolic tag name as a CIP path: `Program:Main.Tank[3].Level`.
pub fn tag_path(name: &str) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    if name.trim().is_empty() {
        return Err("empty tag name".into());
    }
    for seg in name.split('.') {
        let (sym, idx) = match seg.find('[') {
            Some(i) => {
                let inner = seg[i..]
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .ok_or_else(|| format!("bad index in `{seg}`"))?;
                let idx: Vec<u32> = inner
                    .split(',')
                    .map(|n| n.trim().parse::<u32>().map_err(|_| format!("bad index in `{seg}`")))
                    .collect::<Result<_, _>>()?;
                (&seg[..i], idx)
            }
            None => (seg, vec![]),
        };
        if sym.is_empty() || sym.len() > 255 {
            return Err(format!("bad tag name `{name}`"));
        }
        if !sym.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':') {
            return Err(format!("`{sym}`: tag names use letters, digits, _ and Program:"));
        }
        out.push(0x91);
        out.push(sym.len() as u8);
        out.extend_from_slice(sym.as_bytes());
        if sym.len() % 2 == 1 {
            out.push(0);
        }
        for n in idx {
            if n <= 0xFF {
                out.extend_from_slice(&[0x28, n as u8]);
            } else if n <= 0xFFFF {
                out.extend_from_slice(&[0x29, 0]);
                out.extend_from_slice(&(n as u16).to_le_bytes());
            } else {
                out.extend_from_slice(&[0x2A, 0]);
                out.extend_from_slice(&n.to_le_bytes());
            }
        }
    }
    Ok(out)
}

/// Turn a symbolic CIP path back into a tag name (the inverse of [`tag_path`]).
pub fn path_name(p: &[u8]) -> Option<String> {
    path_name_with(p, &|_, _| None)
}

/// Like [`path_name`], also taking Symbol object instances (`class 0x6B, instance n`) in
/// place of a symbolic segment: `instance(scope, n)` gives the name of symbol `n` in the
/// scope named so far ("" for the controller, `Program:Main` for a program).
pub fn path_name_with(mut p: &[u8], instance: &dyn Fn(&str, u32) -> Option<String>) -> Option<String> {
    let mut name = String::new();
    let mut idx: Vec<u32> = vec![];
    let flush = |name: &mut String, idx: &mut Vec<u32>| {
        if !idx.is_empty() {
            name.push('[');
            name.push_str(&idx.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(","));
            name.push(']');
            idx.clear();
        }
    };
    while !p.is_empty() {
        match p[0] {
            0x91 => {
                flush(&mut name, &mut idx);
                let n = *p.get(1)? as usize;
                let sym = std::str::from_utf8(p.get(2..2 + n)?).ok()?;
                if !name.is_empty() {
                    name.push('.');
                }
                name.push_str(sym);
                p = &p[(2 + n + n % 2).min(p.len())..];
            }
            0x28 => {
                idx.push(*p.get(1)? as u32);
                p = &p[2..];
            }
            0x29 => {
                idx.push(u16::from_le_bytes(p.get(2..4)?.try_into().ok()?) as u32);
                p = &p[4..];
            }
            0x2A => {
                idx.push(u32::from_le_bytes(p.get(2..6)?.try_into().ok()?));
                p = &p[6..];
            }
            0x20 => {
                flush(&mut name, &mut idx);
                let (class, n, rest) = logical(p)?;
                if class != crate::services::eip_sym::SYMBOL_CLASS {
                    return None;
                }
                name = instance(&name, n)?;
                p = rest;
            }
            _ => return None,
        }
    }
    flush(&mut name, &mut idx);
    (!name.is_empty()).then_some(name)
}

/// A class and instance logical segment pair: `0x20 class, 0x24 n` or `0x25 0 n16`.
/// Returns the class, the instance and what follows.
fn logical(p: &[u8]) -> Option<(u8, u32, &[u8])> {
    if *p.first()? != 0x20 {
        return None;
    }
    let class = *p.get(1)?;
    match *p.get(2)? {
        0x24 => Some((class, *p.get(3)? as u32, &p[4..])),
        0x25 => Some((class, u16::from_le_bytes(p.get(4..6)?.try_into().ok()?) as u32, &p[6..])),
        _ => None,
    }
}

// ------------------------------------------------------------------ encapsulation

const REGISTER_SESSION: u16 = 0x65;
const UNREGISTER_SESSION: u16 = 0x66;
const SEND_RR_DATA: u16 = 0x6F;
const SEND_UNIT_DATA: u16 = 0x70;
const LIST_IDENTITY: u16 = 0x63;
const LIST_SERVICES: u16 = 0x04;

const READ_TAG: u8 = 0x4C;
const WRITE_TAG: u8 = 0x4D;
const UNCONNECTED_SEND: u8 = 0x52;
const MULTIPLE_SERVICE: u8 = 0x0A;
const GET_ATTRIBUTES_ALL: u8 = 0x01;
const GET_ATTRIBUTE_LIST: u8 = 0x03;
const GET_INSTANCE_ATTRIBUTE_LIST: u8 = 0x55;
const FORWARD_OPEN: u8 = 0x54;
const LARGE_FORWARD_OPEN: u8 = 0x5B;
const FORWARD_CLOSE: u8 = 0x4E;

/// The Identity object (class 1, instance 1).
const IDENTITY: [u8; 4] = [0x20, 0x01, 0x24, 0x01];
/// The controller's program name object (class 0x64, instance 1).
const CONTROLLER_NAME: [u8; 4] = [0x20, 0x64, 0x24, 0x01];
/// What the simulator says it is: Rockwell Automation, a PLC, product code and revision
/// of a ControlLogix 5580 on firmware 33.11.
const VENDOR: u16 = 1;
const DEVICE_TYPE: u16 = 0x0E;
const PRODUCT_CODE: u16 = 0x0055;
const REVISION: [u8; 2] = [33, 11];
const SERIAL: u32 = 0x434F5750; // "COWP"
/// Most Forward Open connections one TCP session may hold.
const MAX_CONNECTIONS: usize = 32;

/// The Connection Manager object (class 6, instance 1).
const CONNECTION_MANAGER: [u8; 4] = [0x20, 0x06, 0x24, 0x01];
/// The Message Router (class 2, instance 1).
const MESSAGE_ROUTER: [u8; 4] = [0x20, 0x02, 0x24, 0x01];
/// How deep Unconnected Send / Multiple Service Packet requests may nest. A real
/// client needs two (a Multiple Service Packet inside an Unconnected Send).
const MAX_NESTING: usize = 4;
/// Most requests one Multiple Service Packet may carry.
const MAX_SERVICES: usize = 256;
/// Largest Multiple Service Packet reply (its offsets are u16).
const MAX_REPLY: usize = u16::MAX as usize;
/// CIP general status: resource unavailable.
const RESOURCE_UNAVAILABLE: u8 = 0x02;
/// CIP general status: reply data too large.
const REPLY_TOO_LARGE: u8 = 0x11;

struct Encap {
    command: u16,
    session: u32,
    status: u32,
    context: [u8; 8],
    data: Vec<u8>,
}

impl Encap {
    fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(24 + self.data.len());
        out.extend_from_slice(&self.command.to_le_bytes());
        out.extend_from_slice(&(self.data.len() as u16).to_le_bytes());
        out.extend_from_slice(&self.session.to_le_bytes());
        out.extend_from_slice(&self.status.to_le_bytes());
        out.extend_from_slice(&self.context);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&self.data);
        out
    }

    async fn read(sock: &mut TcpStream) -> std::io::Result<Self> {
        let mut h = [0u8; 24];
        sock.read_exact(&mut h).await?;
        let len = u16::from_le_bytes([h[2], h[3]]) as usize;
        let mut data = vec![0u8; len];
        sock.read_exact(&mut data).await?;
        Ok(Self {
            command: u16::from_le_bytes([h[0], h[1]]),
            session: u32::from_le_bytes(h[4..8].try_into().unwrap()),
            status: u32::from_le_bytes(h[8..12].try_into().unwrap()),
            context: h[12..20].try_into().unwrap(),
            data,
        })
    }
}

/// SendRRData payload around an unconnected message.
fn rr_data(msg: &[u8]) -> Vec<u8> {
    let mut d = vec![0, 0, 0, 0, 0x0A, 0x00]; // interface handle, timeout
    d.extend_from_slice(&2u16.to_le_bytes()); // item count
    d.extend_from_slice(&[0, 0, 0, 0]); // null address item
    d.extend_from_slice(&0x00B2u16.to_le_bytes());
    d.extend_from_slice(&(msg.len() as u16).to_le_bytes());
    d.extend_from_slice(msg);
    d
}

/// The unconnected data item of a SendRRData payload.
fn rr_message(d: &[u8]) -> Option<&[u8]> {
    let mut p = d.get(6..)?;
    let count = u16::from_le_bytes(p.get(..2)?.try_into().ok()?);
    p = &p[2..];
    for _ in 0..count {
        let ty = u16::from_le_bytes(p.get(..2)?.try_into().ok()?);
        let len = u16::from_le_bytes(p.get(2..4)?.try_into().ok()?) as usize;
        let body = p.get(4..4 + len)?;
        if ty == 0x00B2 {
            return Some(body);
        }
        p = &p[4 + len..];
    }
    None
}

/// A Message Router request: service, path (in words) and data.
fn mr_request(service: u8, path: &[u8], data: &[u8]) -> Vec<u8> {
    let mut m = vec![service, (path.len() / 2) as u8];
    m.extend_from_slice(path);
    m.extend_from_slice(data);
    m
}

// ------------------------------------------------------------------ client

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClientSettings {
    host: String,
    #[serde(default = "default_port")]
    port: u16,
    /// The controller's backplane slot (ControlLogix: the CPU's slot; CompactLogix: 0).
    #[serde(default)]
    slot: u8,
    /// Send requests straight to the Message Router instead of routing to `slot`
    /// (Micro800, and devices without a backplane).
    #[serde(default)]
    direct: bool,
    #[serde(default = "default_poll")]
    poll_ms: u64,
    #[serde(default = "default_timeout")]
    timeout_ms: u64,
}

fn default_port() -> u16 {
    44818
}
fn default_poll() -> u64 {
    1000
}
fn default_timeout() -> u64 {
    3000
}

struct Plc {
    sock: TcpStream,
    session: u32,
    slot: u8,
    direct: bool,
    timeout: Duration,
}

/// A CIP error reply.
#[derive(Debug)]
struct CipError(u8, u16);

impl std::fmt::Display for CipError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let what = match self.0 {
            0x04 => "the tag name is malformed",
            0x05 => "no such tag",
            0x06 => "the reply is too big",
            0x08 => "service not supported",
            0x0F => "permission denied",
            0x13 | 0x15 => "wrong amount of data",
            0xFF if self.1 == 0x2107 => "the data type doesn't match the tag",
            _ => "CIP error",
        };
        write!(f, "{what} (status 0x{:02X}", self.0)?;
        if self.1 != 0 {
            write!(f, ", 0x{:04X}", self.1)?;
        }
        write!(f, ")")
    }
}

impl std::error::Error for CipError {}

impl Plc {
    async fn connect(host: &str, port: u16, slot: u8, direct: bool, timeout: Duration) -> Result<Self> {
        let sock = tokio::time::timeout(timeout, TcpStream::connect((host, port)))
            .await
            .map_err(|_| anyhow!("timed out connecting to {host}:{port}"))??;
        sock.set_nodelay(true)?;
        let mut plc = Self { sock, session: 0, slot, direct, timeout };
        let reply = plc
            .exchange(Encap { command: REGISTER_SESSION, session: 0, status: 0, context: [0; 8], data: vec![1, 0, 0, 0] })
            .await?;
        plc.session = reply.session;
        Ok(plc)
    }

    async fn exchange(&mut self, e: Encap) -> Result<Encap> {
        let cmd = e.command;
        tokio::time::timeout(self.timeout, async {
            self.sock.write_all(&e.bytes()).await?;
            loop {
                let r = Encap::read(&mut self.sock).await?;
                if r.command == cmd {
                    if r.status != 0 {
                        bail!("encapsulation error 0x{:X}", r.status);
                    }
                    return Ok(r);
                }
            }
        })
        .await
        .map_err(|_| anyhow!("timed out"))?
    }

    /// Send a Message Router request, routed to the slot unless direct; return the reply data.
    async fn request(&mut self, service: u8, path: &[u8], data: &[u8]) -> Result<Vec<u8>> {
        let req = mr_request(service, path, data);
        let msg = if self.direct {
            req
        } else {
            let mut d = vec![0x0A, 0x0E]; // priority/tick, timeout ticks
            d.extend_from_slice(&(req.len() as u16).to_le_bytes());
            d.extend_from_slice(&req);
            if req.len() % 2 == 1 {
                d.push(0);
            }
            d.extend_from_slice(&[1, 0, 1, self.slot]); // route: 1 word, backplane port 1, slot
            mr_request(UNCONNECTED_SEND, &CONNECTION_MANAGER, &d)
        };
        let r = self
            .exchange(Encap { command: SEND_RR_DATA, session: self.session, status: 0, context: [0; 8], data: rr_data(&msg) })
            .await?;
        let m = rr_message(&r.data).ok_or_else(|| anyhow!("malformed reply"))?;
        if m.len() < 4 || m[0] != service | 0x80 {
            bail!("unexpected reply");
        }
        let ext_words = m[3] as usize;
        let ext = if ext_words > 0 && m.len() >= 6 { u16::from_le_bytes([m[4], m[5]]) } else { 0 };
        if m[2] != 0 && m[2] != 0x06 {
            return Err(CipError(m[2], ext).into());
        }
        Ok(m.get(4 + 2 * ext_words..).unwrap_or_default().to_vec())
    }

    async fn read_tag(&mut self, name: &str) -> Result<(CipType, Value)> {
        let path = tag_path(name).map_err(|e| anyhow!(e))?;
        let d = self.request(READ_TAG, &path, &1u16.to_le_bytes()).await?;
        if d.len() < 2 {
            bail!("short reply");
        }
        let code = u16::from_le_bytes([d[0], d[1]]);
        let (ty, rest) = if code == STRUCT {
            let h = d.get(2..4).ok_or_else(|| anyhow!("short reply"))?;
            (CipType { code, handle: Some(u16::from_le_bytes([h[0], h[1]])) }, &d[4..])
        } else {
            (CipType { code, handle: None }, &d[2..])
        };
        Ok((ty, decode_value(ty, rest).map_err(|e| anyhow!(e))?))
    }

    async fn write_tag(&mut self, name: &str, ty: CipType, v: &Value) -> Result<()> {
        let path = tag_path(name).map_err(|e| anyhow!(e))?;
        let mut d = ty.code.to_le_bytes().to_vec();
        if let Some(h) = ty.handle {
            d.extend_from_slice(&h.to_le_bytes());
        }
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&encode_value(ty, v).map_err(|e| anyhow!(e))?);
        self.request(WRITE_TAG, &path, &d).await?;
        Ok(())
    }
}

fn cip_name(t: &TagDef) -> &str {
    t.cip_tag.as_deref().unwrap_or(&t.name)
}

pub async fn client(ctx: &mut Ctx) -> Result<()> {
    let s: ClientSettings = ctx.settings()?;
    let id = ctx.def.id.clone();
    let tags = ctx.def.tags.clone();
    let timeout = Duration::from_millis(s.timeout_ms.max(100));
    let where_ = if s.direct { format!("{}:{}", s.host, s.port) } else { format!("{}:{}, slot {}", s.host, s.port, s.slot) };
    // The type each tag answered with, so writes use the controller's own type (SINT, …).
    let mut types: HashMap<String, CipType> = HashMap::new();
    let mut plc: Option<Plc> = None;
    let mut tick = tokio::time::interval(Duration::from_millis(s.poll_ms.max(50)));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ctx.status.degraded(format!("connecting to {where_}"));

    loop {
        tokio::select! {
            _ = ctx.cancel.cancelled() => return Ok(()),
            _ = tick.tick() => {
                if plc.is_none() {
                    match Plc::connect(&s.host, s.port, s.slot, s.direct, timeout).await {
                        Ok(p) => {
                            plc = Some(p);
                            ctx.status.running(format!("connected to {where_}"));
                        }
                        Err(e) => {
                            for t in &tags { ctx.tags.set_bad(&id, &t.name); }
                            ctx.status.degraded(format!("{where_}: {e:#}"));
                            continue;
                        }
                    }
                }
                let p = plc.as_mut().unwrap();
                let mut failed: Option<String> = None;
                for t in &tags {
                    match p.read_tag(cip_name(t)).await {
                        Ok((ty, v)) => {
                            types.insert(t.name.clone(), ty);
                            match coerce_tag(t, &v) {
                                Ok(v) => ctx.tags.set(&id, &t.name, v, Quality::Good, Origin::Service),
                                Err(_) => ctx.tags.set_bad(&id, &t.name),
                            }
                        }
                        Err(e) => {
                            ctx.tags.set_bad(&id, &t.name);
                            if e.downcast_ref::<CipError>().is_some() {
                                failed.get_or_insert_with(|| format!("{}: {e}", cip_name(t)));
                            } else {
                                // Socket trouble: reconnect on the next tick.
                                failed = Some(format!("{e:#}"));
                                plc = None;
                                break;
                            }
                        }
                    }
                }
                match failed {
                    Some(f) => ctx.status.degraded(format!("{where_}: {f}")),
                    None => ctx.status.running(format!("connected to {where_}")),
                }
            }
            Some(w) = ctx.writes.recv() => {
                let r = async {
                    let t = ctx.def.tag(&w.tag).ok_or_else(|| format!("no tag `{}`", w.tag))?;
                    let p = plc.as_mut().ok_or("not connected to the controller")?;
                    let ty = types.get(&t.name).copied().unwrap_or_else(|| cip_type(t.datatype));
                    p.write_tag(cip_name(t), ty, &w.value).await.map_err(|e| format!("{e:#}"))
                }.await;
                if r.is_ok() {
                    ctx.tags.set(&id, &w.tag, w.value.clone(), Quality::Good, Origin::Service);
                }
                let _ = w.reply.send(r);
            }
        }
    }
}

// ------------------------------------------------------------------ server

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServerSettings {
    #[serde(default = "crate::services::any_host")]
    bind: String,
    #[serde(default = "default_port")]
    port: u16,
    /// Product name in ListIdentity.
    #[serde(default = "default_product")]
    product_name: String,
}

fn default_product() -> String {
    "Cowpoke Logix simulator".into()
}

/// A Logix controller name from the service id: letters, digits and _ only.
fn controller_name(id: &str) -> String {
    let n: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).take(40).collect();
    if n.starts_with(|c: char| c.is_ascii_alphabetic()) { n } else { format!("C_{n}") }
}

struct Sim {
    def: ServiceDef,
    store: TagStore,
    /// Logix tag name (case-insensitive, like Logix) → Cowpoke tag.
    by_name: HashMap<String, usize>,
    product: String,
    next_session: Mutex<u32>,
    /// The tag list clients upload.
    symbols: Symbols,
    /// The controller name (Get Attributes All on class 0x64).
    controller_name: String,
    next_connection: Mutex<u32>,
}

/// One Forward Open connection.
struct Connection {
    /// The originator's T->O connection id: put on our replies.
    to_id: u32,
    serial: u16,
    vendor: u16,
    originator: u32,
}

/// Connections opened on one TCP session, by the O->T id we gave out.
#[derive(Default)]
struct Session {
    connections: HashMap<u32, Connection>,
}

/// A CIP reply: service | 0x80, status and data.
fn mr_reply(service: u8, status: u8, ext: Option<u16>, data: &[u8]) -> Vec<u8> {
    let mut r = vec![service | 0x80, 0, status];
    match ext {
        Some(x) => {
            r.push(1);
            r.extend_from_slice(&x.to_le_bytes());
        }
        None => r.push(0),
    }
    r.extend_from_slice(data);
    r
}

impl Sim {
    /// What a Read Tag / Write Tag path names: a tag, or a structure of tags.
    fn target(&self, path: &[u8]) -> Option<Target> {
        let name = path_name_with(path, &|scope, n| self.symbols.instance_name(scope, n))?;
        self.symbols.resolve(&self.by_name, &name.to_ascii_lowercase())
    }

    fn value(&self, i: usize) -> Value {
        self.store.value(&self.def.id, &self.def.tags[i].name).unwrap_or(Value::Null)
    }

    /// Answer one Message Router request.
    fn handle(&self, m: &[u8]) -> Vec<u8> {
        self.handle_at(m, 0)
    }

    /// Answer one Message Router request nested `depth` levels inside Unconnected Send
    /// or Multiple Service Packet requests. Nesting is capped so a client cannot make
    /// the work (or the stack) grow without bound.
    fn handle_at(&self, m: &[u8], depth: usize) -> Vec<u8> {
        let Some((&service, rest)) = m.split_first() else {
            return mr_reply(0, 0x04, None, &[]);
        };
        let Some((&words, rest)) = rest.split_first() else {
            return mr_reply(service, 0x04, None, &[]);
        };
        let plen = words as usize * 2;
        if rest.len() < plen {
            return mr_reply(service, 0x04, None, &[]);
        }
        let (path, data) = rest.split_at(plen);
        match service {
            READ_TAG if logical(path).is_some_and(|(c, _, rest)| c == TEMPLATE_CLASS && rest.is_empty()) => {
                let t = logical(path).unwrap().1 as u16;
                match self.symbols.template_read(&self.def.tags, t, data) {
                    Some((status, d)) => mr_reply(service, status, None, &d),
                    None => mr_reply(service, 0x05, None, &[]),
                }
            }
            READ_TAG => {
                let (ty, bytes) = match self.target(path) {
                    Some(Target::Tag(i)) => {
                        let t = &self.def.tags[i];
                        let ty = cip_type(t.datatype);
                        let mut b = encode_value(ty, &self.value(i))
                            .or_else(|_| encode_value(ty, &crate::tags::zero(t.datatype)))
                            .unwrap_or_default();
                        if t.datatype == DataType::String {
                            b.resize(STRING_SIZE, 0); // a controller sends the padding too
                        }
                        (ty, b)
                    }
                    Some(Target::Struct(s)) => {
                        (self.symbols.struct_type(s), self.symbols.encode_struct(s, &self.def.tags, &|i| self.value(i)))
                    }
                    None => return mr_reply(service, 0x05, Some(0), &[]),
                };
                let mut out = ty.code.to_le_bytes().to_vec();
                if let Some(h) = ty.handle {
                    out.extend_from_slice(&h.to_le_bytes());
                }
                out.extend(bytes);
                mr_reply(service, 0, None, &out)
            }
            WRITE_TAG => {
                let t = match self.target(path) {
                    Some(Target::Tag(i)) => &self.def.tags[i],
                    Some(Target::Struct(s)) => return self.write_struct(s, data),
                    None => return mr_reply(service, 0x05, Some(0), &[]),
                };
                if !t.writable {
                    return mr_reply(service, 0x0F, None, &[]);
                }
                let Some(code) = data.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]])) else {
                    return mr_reply(service, 0x13, None, &[]);
                };
                let (ty, rest) = if code == STRUCT {
                    let Some(h) = data.get(2..4) else { return mr_reply(service, 0x13, None, &[]) };
                    (CipType { code, handle: Some(u16::from_le_bytes([h[0], h[1]])) }, &data[4..])
                } else {
                    (CipType { code, handle: None }, &data[2..])
                };
                // Like a controller: the type must match the tag's.
                let want = cip_type(t.datatype);
                let compatible = ty == want
                    || (t.datatype != DataType::String && t.datatype != DataType::Bool && ty.handle.is_none() && ty.code != BOOL);
                if !compatible {
                    return mr_reply(service, 0xFF, Some(0x2107), &[]);
                }
                let Some(elem) = rest.get(2..) else { return mr_reply(service, 0x13, None, &[]) };
                let v = match decode_value(ty, elem).and_then(|v| coerce_tag(t, &v)) {
                    Ok(v) => v,
                    Err(_) => return mr_reply(service, 0x13, None, &[]),
                };
                self.store.set(&self.def.id, &t.name, v, Quality::Good, Origin::Service);
                mr_reply(service, 0, None, &[])
            }
            UNCONNECTED_SEND if path == CONNECTION_MANAGER => {
                // priority, ticks, size, embedded request (route path ignored: we are every slot).
                let Some(n) = data.get(2..4).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize) else {
                    return mr_reply(service, 0x13, None, &[]);
                };
                if depth >= MAX_NESTING {
                    return mr_reply(service, RESOURCE_UNAVAILABLE, None, &[]);
                }
                match data.get(4..4 + n) {
                    Some(inner) => self.handle_at(inner, depth + 1),
                    None => mr_reply(service, 0x13, None, &[]),
                }
            }
            MULTIPLE_SERVICE if path == MESSAGE_ROUTER => {
                if depth >= MAX_NESTING {
                    return mr_reply(service, RESOURCE_UNAVAILABLE, None, &[]);
                }
                let count = data.get(..2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).unwrap_or(0);
                if count > MAX_SERVICES {
                    return mr_reply(service, RESOURCE_UNAVAILABLE, None, &[]);
                }
                let offs: Vec<usize> = (0..count)
                    .filter_map(|i| data.get(2 + 2 * i..4 + 2 * i).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize))
                    .collect();
                if offs.len() != count {
                    return mr_reply(service, 0x13, None, &[]);
                }
                // Each request must start after the offset table, after the previous
                // request, and inside the data: no request may cover another's bytes.
                let mut prev = 2 + 2 * count - 1;
                for &o in &offs {
                    if o <= prev || o >= data.len() {
                        return mr_reply(service, 0x13, None, &[]);
                    }
                    prev = o;
                }
                let replies: Vec<Vec<u8>> = (0..count)
                    .map(|i| {
                        let end = offs.get(i + 1).copied().unwrap_or(data.len());
                        self.handle_at(&data[offs[i]..end], depth + 1)
                    })
                    .collect();
                let mut out = (count as u16).to_le_bytes().to_vec();
                let mut off = 2 + 2 * count;
                for r in &replies {
                    out.extend_from_slice(&(off as u16).to_le_bytes());
                    off += r.len();
                }
                if off > MAX_REPLY {
                    return mr_reply(service, REPLY_TOO_LARGE, None, &[]);
                }
                let any_err = replies.iter().any(|r| r.get(2).is_some_and(|&s| s != 0));
                for r in replies {
                    out.extend(r);
                }
                mr_reply(service, if any_err { 0x1E } else { 0 }, None, &out)
            }
            GET_ATTRIBUTES_ALL if path == IDENTITY => mr_reply(service, 0, None, &self.identity_attributes()),
            GET_ATTRIBUTES_ALL if path == CONTROLLER_NAME => {
                let mut d = (self.controller_name.len() as u16).to_le_bytes().to_vec();
                d.extend_from_slice(self.controller_name.as_bytes());
                mr_reply(service, 0, None, &d)
            }
            GET_INSTANCE_ATTRIBUTE_LIST => {
                // [Program:Name] class 0x6B, first instance.
                let (scope, rest) = match path.first() {
                    Some(0x91) => {
                        let n = path.get(1).copied().unwrap_or(0) as usize;
                        let Some(name) = path.get(2..2 + n).and_then(|b| std::str::from_utf8(b).ok()) else {
                            return mr_reply(service, 0x04, None, &[]);
                        };
                        (name, &path[(2 + n + n % 2).min(path.len())..])
                    }
                    _ => ("", path),
                };
                match logical(rest) {
                    Some((SYMBOL_CLASS, start, [])) => {
                        let (status, d) = self.symbols.list(&self.def.tags, scope, start, data);
                        mr_reply(service, status, None, &d)
                    }
                    _ => mr_reply(service, 0x05, None, &[]),
                }
            }
            GET_ATTRIBUTE_LIST => match logical(path) {
                Some((TEMPLATE_CLASS, t, [])) => match self.symbols.template_attributes(&self.def.tags, t as u16, data) {
                    Some(d) => mr_reply(service, 0, None, &d),
                    None => mr_reply(service, 0x05, None, &[]),
                },
                _ => mr_reply(service, 0x08, None, &[]),
            },
            _ => mr_reply(service, 0x08, None, &[]),
        }
    }

    /// Write Tag on a whole structure: every member at once.
    fn write_struct(&self, s: u16, data: &[u8]) -> Vec<u8> {
        let want = self.symbols.struct_type(s);
        if data.get(..4) != Some(&[&want.code.to_le_bytes()[..], &want.handle.unwrap().to_le_bytes()].concat()[..]) {
            return mr_reply(WRITE_TAG, 0xFF, Some(0x2107), &[]);
        }
        let Some(body) = data.get(6..) else { return mr_reply(WRITE_TAG, 0x13, None, &[]) };
        let vals = match self.symbols.decode_struct(s, &self.def.tags, body) {
            Ok(v) => v,
            Err(_) => return mr_reply(WRITE_TAG, 0x13, None, &[]),
        };
        let mut set = vec![];
        for (i, v) in vals {
            let t = &self.def.tags[i];
            if !t.writable {
                return mr_reply(WRITE_TAG, 0x0F, None, &[]);
            }
            match coerce_tag(t, &v) {
                Ok(v) => set.push((t, v)),
                Err(_) => return mr_reply(WRITE_TAG, 0x13, None, &[]),
            }
        }
        for (t, v) in set {
            self.store.set(&self.def.id, &t.name, v, Quality::Good, Origin::Service);
        }
        mr_reply(WRITE_TAG, 0, None, &[])
    }

    /// Identity object attributes 1-7, as Get Attributes All returns them.
    fn identity_attributes(&self) -> Vec<u8> {
        let mut d = VENDOR.to_le_bytes().to_vec();
        d.extend_from_slice(&DEVICE_TYPE.to_le_bytes());
        d.extend_from_slice(&PRODUCT_CODE.to_le_bytes());
        d.extend_from_slice(&REVISION);
        d.extend_from_slice(&0x0060u16.to_le_bytes()); // status: owned, run mode
        d.extend_from_slice(&SERIAL.to_le_bytes());
        let name = &self.product.as_bytes()[..self.product.len().min(32)];
        d.push(name.len() as u8);
        d.extend_from_slice(name);
        d
    }

    /// A request that arrived with SendRRData: connection manager services that open and
    /// close connections on this session, anything else to the message router.
    fn unconnected(&self, m: &[u8], session: &mut Session) -> Vec<u8> {
        match (m.first(), m.get(1..6)) {
            (Some(&s @ (FORWARD_OPEN | LARGE_FORWARD_OPEN)), Some(p)) if p == [2, 0x20, 0x06, 0x24, 0x01] => {
                self.forward_open(s, &m[6..], session)
            }
            (Some(&FORWARD_CLOSE), Some(p)) if p == [2, 0x20, 0x06, 0x24, 0x01] => self.forward_close(&m[6..], session),
            _ => self.handle(m),
        }
    }

    /// Forward Open / Large Forward Open: open a class 3 connection to the message router.
    fn forward_open(&self, service: u8, d: &[u8], session: &mut Session) -> Vec<u8> {
        // priority, ticks, O->T id, T->O id, serial, vendor, originator serial, multiplier,
        // 3 reserved, O->T RPI, O->T params, T->O RPI, T->O params, trigger, path.
        let params = if service == LARGE_FORWARD_OPEN { 4 } else { 2 };
        let min = 32 + 2 * params;
        if d.len() < min {
            return mr_reply(service, 0x13, None, &[]);
        }
        let to_id = u32::from_le_bytes(d[6..10].try_into().unwrap());
        let serial = u16::from_le_bytes([d[10], d[11]]);
        let vendor = u16::from_le_bytes([d[12], d[13]]);
        let originator = u32::from_le_bytes(d[14..18].try_into().unwrap());
        let ot_rpi = &d[22..26];
        let to_rpi = &d[26 + params..30 + params];
        let trigger = d[30 + 2 * params];
        let triple = || {
            let mut r = serial.to_le_bytes().to_vec();
            r.extend_from_slice(&vendor.to_le_bytes());
            r.extend_from_slice(&originator.to_le_bytes());
            r
        };
        if trigger & 0x0F != 3 {
            // Only explicit messaging (transport class 3): "transport class not supported".
            let mut r = triple();
            r.extend_from_slice(&[0, 0]);
            return mr_reply(service, 0x01, Some(0x0103), &r);
        }
        if session.connections.len() >= MAX_CONNECTIONS
            || session.connections.values().any(|c| (c.serial, c.vendor, c.originator) == (serial, vendor, originator))
        {
            // "Connection in use or duplicate Forward Open" / out of connections.
            let ext = if session.connections.len() >= MAX_CONNECTIONS { 0x0113 } else { 0x0100 };
            let mut r = triple();
            r.extend_from_slice(&[0, 0]);
            return mr_reply(service, 0x01, Some(ext), &r);
        }
        let ot_id = {
            let mut n = self.next_connection.lock();
            *n = n.wrapping_add(1).max(1);
            0x4350_0000 | (*n & 0xFFFF) // "CP" and a counter
        };
        session.connections.insert(ot_id, Connection { to_id, serial, vendor, originator });
        let mut r = ot_id.to_le_bytes().to_vec();
        r.extend_from_slice(&to_id.to_le_bytes());
        r.extend(triple());
        r.extend_from_slice(ot_rpi); // actual packet intervals: as asked
        r.extend_from_slice(to_rpi);
        r.extend_from_slice(&[0, 0]); // no application reply, reserved
        mr_reply(service, 0, None, &r)
    }

    /// Forward Close: drop the connection the triple names.
    fn forward_close(&self, d: &[u8], session: &mut Session) -> Vec<u8> {
        if d.len() < 10 {
            return mr_reply(FORWARD_CLOSE, 0x13, None, &[]);
        }
        let serial = u16::from_le_bytes([d[2], d[3]]);
        let vendor = u16::from_le_bytes([d[4], d[5]]);
        let originator = u32::from_le_bytes(d[6..10].try_into().unwrap());
        let mut r = d[2..10].to_vec();
        r.extend_from_slice(&[0, 0]);
        let before = session.connections.len();
        session.connections.retain(|_, c| (c.serial, c.vendor, c.originator) != (serial, vendor, originator));
        if session.connections.len() == before {
            // "Connection not found at target application".
            return mr_reply(FORWARD_CLOSE, 0x01, Some(0x0107), &r);
        }
        mr_reply(FORWARD_CLOSE, 0, None, &r)
    }

    /// SendUnitData: a request on an open connection. None if the payload is malformed or
    /// names no connection of this session.
    fn connected(&self, d: &[u8], session: &Session) -> Option<Vec<u8>> {
        let mut p = d.get(6..)?;
        let count = u16::from_le_bytes(p.get(..2)?.try_into().ok()?);
        p = &p[2..];
        let (mut id, mut msg) = (None, None);
        for _ in 0..count {
            let ty = u16::from_le_bytes(p.get(..2)?.try_into().ok()?);
            let len = u16::from_le_bytes(p.get(2..4)?.try_into().ok()?) as usize;
            let body = p.get(4..4 + len)?;
            match ty {
                0x00A1 => id = Some(u32::from_le_bytes(body.get(..4)?.try_into().ok()?)),
                0x00B1 => msg = Some(body),
                _ => {}
            }
            p = &p[4 + len..];
        }
        let conn = session.connections.get(&id?)?;
        let msg = msg?;
        let (seq, m) = (msg.get(..2)?, msg.get(2..)?);
        let reply = self.handle(m);
        let mut out = vec![0, 0, 0, 0, 0, 0]; // interface handle, timeout
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&0x00A1u16.to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&conn.to_id.to_le_bytes());
        out.extend_from_slice(&0x00B1u16.to_le_bytes());
        out.extend_from_slice(&((reply.len() + 2) as u16).to_le_bytes());
        out.extend_from_slice(seq);
        out.extend(reply);
        Some(out)
    }

    fn identity(&self, local: std::net::SocketAddr) -> Vec<u8> {
        let mut item = vec![1, 0]; // encapsulation protocol version
        // Socket address, big-endian: family, port, address, zero.
        item.extend_from_slice(&2u16.to_be_bytes());
        item.extend_from_slice(&local.port().to_be_bytes());
        match local.ip() {
            std::net::IpAddr::V4(ip) => item.extend_from_slice(&ip.octets()),
            std::net::IpAddr::V6(ip) => item.extend_from_slice(&ip.to_ipv4_mapped().map(|i| i.octets()).unwrap_or([0; 4])),
        }
        item.extend_from_slice(&[0; 8]);
        item.extend(self.identity_attributes());
        item.push(3); // state: operational
        let mut d = 1u16.to_le_bytes().to_vec();
        d.extend_from_slice(&0x000Cu16.to_le_bytes());
        d.extend_from_slice(&(item.len() as u16).to_le_bytes());
        d.extend(item);
        d
    }

    async fn serve(self: Arc<Self>, mut sock: TcpStream) -> Result<()> {
        let local = sock.local_addr()?;
        let mut session = 0u32;
        let mut connections = Session::default();
        loop {
            let e = match Encap::read(&mut sock).await {
                Ok(e) => e,
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
                Err(e) => return Err(e.into()),
            };
            let mut r = Encap { command: e.command, session: e.session, status: 0, context: e.context, data: vec![] };
            match e.command {
                REGISTER_SESSION => {
                    let mut n = self.next_session.lock();
                    *n = n.wrapping_add(1).max(1);
                    session = *n;
                    r.session = session;
                    r.data = vec![1, 0, 0, 0];
                }
                UNREGISTER_SESSION => return Ok(()),
                LIST_IDENTITY => r.data = self.identity(local),
                LIST_SERVICES => {
                    let mut d = 1u16.to_le_bytes().to_vec();
                    d.extend_from_slice(&0x0100u16.to_le_bytes());
                    d.extend_from_slice(&20u16.to_le_bytes());
                    d.extend_from_slice(&1u16.to_le_bytes());
                    d.extend_from_slice(&0x0020u16.to_le_bytes()); // supports CIP over TCP
                    let mut name = *b"Communications\0\0";
                    name[15] = 0;
                    d.extend_from_slice(&name);
                    r.data = d;
                }
                SEND_RR_DATA if session != 0 && e.session == session => match rr_message(&e.data) {
                    Some(m) => r.data = rr_data(&self.unconnected(m, &mut connections)),
                    None => r.status = 0x03,
                },
                SEND_UNIT_DATA if session != 0 && e.session == session => {
                    match self.connected(&e.data, &connections) {
                        Some(d) => r.data = d,
                        None => r.status = 0x03,
                    }
                }
                SEND_RR_DATA | SEND_UNIT_DATA => r.status = 0x64, // invalid session handle
                _ => r.status = 0x01, // unsupported command
            }
            sock.write_all(&r.bytes()).await?;
        }
    }
}

pub async fn server(ctx: &mut Ctx) -> Result<()> {
    let s: ServerSettings = ctx.settings()?;
    let by_name = ctx
        .def
        .tags
        .iter()
        .enumerate()
        .map(|(i, t)| (cip_name(t).to_ascii_lowercase(), i))
        .collect();
    let sim = Arc::new(Sim {
        def: ctx.def.clone(),
        store: ctx.tags.clone(),
        by_name,
        product: s.product_name.clone(),
        next_session: Mutex::new(0),
        symbols: Symbols::new(&ctx.def.tags, |t| cip_name(t).to_string()),
        controller_name: controller_name(&ctx.def.id),
        next_connection: Mutex::new(0),
    });
    let listener = crate::services::listen(&s.bind, s.port).await?;
    ctx.status.running(format!("Logix simulator on {}", listener.local_addr()?));
    let accept = async move {
        loop {
            let (sock, addr) = listener.accept().await?;
            let _ = sock.set_nodelay(true);
            let sim = sim.clone();
            tokio::spawn(async move {
                if let Err(e) = sim.serve(sock).await {
                    tracing::debug!("eip client {addr}: {e:#}");
                }
            });
        }
        #[allow(unreachable_code)]
        Ok::<(), std::io::Error>(())
    };
    tokio::select! {
        r = accept => r.context("EtherNet/IP server stopped")?,
        _ = crate::services::idle_until_cancelled(ctx) => {}
    }
    Ok(())
}

/// Check settings without running the service.
pub fn check_settings(mode: Mode, v: &Value) -> Result<(), String> {
    let r = match mode {
        Mode::Server => serde_json::from_value::<ServerSettings>(v.clone()).map(|_| ()),
        Mode::Client => serde_json::from_value::<ClientSettings>(v.clone()).map(|_| ()),
    };
    r.map_err(|e| format!("settings: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip() {
        for n in ["Level", "Program:Main.Level", "Tank[3].Temp", "Grid[1,2]", "Big[70000]"] {
            let p = tag_path(n).unwrap();
            assert_eq!(p.len() % 2, 0, "{n}");
            assert_eq!(path_name(&p).as_deref(), Some(n));
        }
        assert!(tag_path("bad name").is_err());
    }

    #[test]
    fn values_round_trip() {
        for (dt, v) in [
            (DataType::Bool, json!(true)),
            (DataType::Int16, json!(-12)),
            (DataType::Int32, json!(123456)),
            (DataType::Int64, json!(-9_000_000_000i64)),
            (DataType::Float32, json!(1.5)),
            (DataType::Float64, json!(0.1)),
            (DataType::String, json!("Cow1")),
        ] {
            let ty = cip_type(dt);
            assert_eq!(decode_value(ty, &encode_value(ty, &v).unwrap()).unwrap(), v, "{dt:?}");
        }
        let sint = CipType { code: SINT, handle: None };
        assert_eq!(decode_value(sint, &encode_value(sint, &json!(-5)).unwrap()).unwrap(), json!(-5));
    }

    fn sim() -> Sim {
        let def: ServiceDef = serde_yaml::from_str(
            "id: es\nkind: eip\nmode: server\ntags: [{ name: level, datatype: float32, cip_tag: Level, initial: 2.5 }]\n",
        )
        .unwrap();
        let by_name = def.tags.iter().enumerate().map(|(i, t)| (cip_name(t).to_ascii_lowercase(), i)).collect();
        let symbols = Symbols::new(&def.tags, |t| cip_name(t).to_string());
        Sim {
            def,
            store: TagStore::new(),
            by_name,
            product: default_product(),
            next_session: Mutex::new(0),
            symbols,
            controller_name: "es".into(),
            next_connection: Mutex::new(0),
        }
    }

    fn read_level() -> Vec<u8> {
        let p = tag_path("Level").unwrap();
        let mut m = vec![READ_TAG, (p.len() / 2) as u8];
        m.extend_from_slice(&p);
        m.extend_from_slice(&1u16.to_le_bytes());
        m
    }

    /// A Multiple Service Packet carrying `reqs`, with the given offsets (or the right ones).
    fn msp(reqs: &[Vec<u8>], offs: Option<&[u16]>) -> Vec<u8> {
        let mut m = vec![MULTIPLE_SERVICE, 2];
        m.extend_from_slice(&MESSAGE_ROUTER);
        m.extend_from_slice(&(offs.map_or(reqs.len(), |o| o.len()) as u16).to_le_bytes());
        let mut off = 2 + 2 * reqs.len();
        let mut table = Vec::new();
        for r in reqs {
            table.push(off as u16);
            off += r.len();
        }
        for o in offs.unwrap_or(&table) {
            m.extend_from_slice(&o.to_le_bytes());
        }
        for r in reqs {
            m.extend_from_slice(r);
        }
        m
    }

    fn unconnected_send(inner: &[u8]) -> Vec<u8> {
        let mut m = vec![UNCONNECTED_SEND, 2];
        m.extend_from_slice(&CONNECTION_MANAGER);
        m.extend_from_slice(&[0x0A, 0x05]);
        m.extend_from_slice(&(inner.len() as u16).to_le_bytes());
        m.extend_from_slice(inner);
        m
    }

    #[test]
    fn multiple_service_in_unconnected_send_works() {
        let s = sim();
        let r = s.handle(&unconnected_send(&msp(&[read_level(), read_level()], None)));
        assert_eq!(&r[..3], &[MULTIPLE_SERVICE | 0x80, 0, 0], "{r:?}");
        assert_eq!(u16::from_le_bytes([r[4], r[5]]), 2);
    }

    #[test]
    fn overlapping_multiple_service_offsets_are_refused() {
        let s = sim();
        let inner = read_level();
        let len = (2 + 2 * 3 + inner.len()) as u16;
        // Entries 0 and 2 both cover the whole payload: the doubling attack.
        let r = s.handle(&msp(&[inner.clone()], Some(&[8, len, 8])));
        assert_eq!(r[2], 0x13, "{r:?}");
        // Offsets inside the offset table, or past the data, are refused too.
        assert_eq!(s.handle(&msp(&[inner.clone()], Some(&[0])))[2], 0x13);
        assert_eq!(s.handle(&msp(&[inner], Some(&[500])))[2], 0x13);
    }

    #[test]
    fn forward_open_connected_read_and_close() {
        let s = sim();
        let mut session = Session::default();
        // Large Forward Open as pycomm3 sends it: class 3, connection to the message router.
        let mut fo = vec![LARGE_FORWARD_OPEN, 2, 0x20, 0x06, 0x24, 0x01, 0x0A, 0x05];
        fo.extend_from_slice(&0u32.to_le_bytes()); // O->T id: ours to pick
        fo.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // T->O id
        fo.extend_from_slice(&[7, 0, 0x4D, 0x10, 1, 2, 3, 4, 7, 0, 0, 0]); // serial, vendor, orig, mult
        fo.extend_from_slice(&[0x01, 0x40, 0x20, 0x00, 0xA0, 0x0F, 0x00, 0x42]); // RPI, params
        fo.extend_from_slice(&[0x01, 0x40, 0x20, 0x00, 0xA0, 0x0F, 0x00, 0x42]);
        fo.extend_from_slice(&[0xA3, 3, 0x01, 0x00, 0x20, 0x02, 0x24, 0x01]);
        let r = s.unconnected(&fo, &mut session);
        assert_eq!(&r[..3], &[LARGE_FORWARD_OPEN | 0x80, 0, 0], "{r:?}");
        let ot = u32::from_le_bytes(r[4..8].try_into().unwrap());
        assert_eq!(&r[8..12], &0x1234_5678u32.to_le_bytes());

        // SendUnitData on that connection carries a Read Tag; the reply names the T->O id.
        let send = |id: u32, session: &Session| {
            let msg = read_level();
            let mut d = vec![0, 0, 0, 0, 0, 0, 2, 0, 0xA1, 0, 4, 0];
            d.extend_from_slice(&id.to_le_bytes());
            d.extend_from_slice(&[0xB1, 0]);
            d.extend_from_slice(&((msg.len() + 2) as u16).to_le_bytes());
            d.extend_from_slice(&[9, 0]);
            d.extend_from_slice(&msg);
            s.connected(&d, session)
        };
        let d = send(ot, &session).unwrap();
        assert_eq!(&d[12..16], &0x1234_5678u32.to_le_bytes());
        assert_eq!(&d[20..22], &[9, 0], "sequence echoed");
        assert_eq!(&d[22..25], &[READ_TAG | 0x80, 0, 0]);
        assert!(send(ot + 1, &session).is_none(), "unknown connection");

        // Forward Close by the same triple.
        let fc = [FORWARD_CLOSE, 2, 0x20, 0x06, 0x24, 0x01, 0x0A, 0x05, 7, 0, 0x4D, 0x10, 1, 2, 3, 4, 3, 0, 1, 0, 0x20, 2, 0x24, 1];
        assert_eq!(s.unconnected(&fc, &mut session)[2], 0);
        assert!(session.connections.is_empty());
        assert!(send(ot, &session).is_none());
    }

    #[test]
    fn identity_and_symbol_instance_paths() {
        let s = sim();
        let r = s.handle(&[GET_ATTRIBUTES_ALL, 2, 0x20, 0x01, 0x24, 0x01]);
        assert_eq!(&r[..3], &[GET_ATTRIBUTES_ALL | 0x80, 0, 0]);
        assert_eq!(&r[4..6], &VENDOR.to_le_bytes());
        // Read Tag by Symbol instance (instance 1 is `Level`), as pycomm3 addresses tags.
        let r = s.handle(&[READ_TAG, 2, 0x20, SYMBOL_CLASS, 0x24, 0x01, 1, 0]);
        assert_eq!(&r[..3], &[READ_TAG | 0x80, 0, 0], "{r:?}");
        assert_eq!(&r[4..6], &REAL.to_le_bytes());
    }

    #[test]
    fn deep_nesting_is_refused_quickly() {
        let s = sim();
        // Thousands of nested Unconnected Sends would overflow the stack without a limit.
        let mut m = read_level();
        for _ in 0..5000 {
            m = unconnected_send(&m);
        }
        let r = s.handle(&m);
        assert_eq!(r[0], UNCONNECTED_SEND | 0x80);
        assert_ne!(r[2], 0, "{r:?}");
        // Nested Multiple Service Packets are refused past the limit.
        let mut m = read_level();
        for _ in 0..30 {
            m = msp(&[m], None);
        }
        let r = s.handle(&m);
        assert_eq!(r[0], MULTIPLE_SERVICE | 0x80);
        assert_ne!(r[2], 0, "{r:?}");
        // ...but a few levels still work.
        let r = s.handle(&msp(&[msp(&[read_level()], None)], None));
        assert_eq!(r[2], 0, "{r:?}");
    }
}
