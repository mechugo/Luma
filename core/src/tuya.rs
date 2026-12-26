//! Protocolo local Tuya (3.3, 3.4 e 3.5) — o que a lâmpada Positivo fala na rede.
//!
//! Baseado no comportamento do tinytuya (github.com/jasonacox/tinytuya):
//!   * 3.3 → frames 0x55AA, AES-128-ECB com a local key, CRC32
//!   * 3.4 → frames 0x55AA, chave de sessão negociada, HMAC-SHA256
//!   * 3.5 → frames 0x6699, chave de sessão negociada, AES-128-GCM

use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aes::cipher::generic_array::GenericArray;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit};
use aes::Aes128;
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes128Gcm, Nonce};
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use serde_json::{json, Map, Value};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

pub const PORT: u16 = 6668;

pub const CMD_SESS_START: u32 = 0x03;
pub const CMD_SESS_RESP: u32 = 0x04;
pub const CMD_SESS_FINISH: u32 = 0x05;
pub const CMD_CONTROL: u32 = 0x07;
pub const CMD_STATUS: u32 = 0x08;
pub const CMD_HEARTBEAT: u32 = 0x09;
pub const CMD_DP_QUERY: u32 = 0x0a;
pub const CMD_CONTROL_NEW: u32 = 0x0d;
pub const CMD_DP_QUERY_NEW: u32 = 0x10;
pub const CMD_UPDATEDPS: u32 = 0x12;
pub const CMD_REQ_DEVINFO: u32 = 0x25;
pub const CMD_LAN_EXT_STREAM: u32 = 0x40;

const NO_HEADER_CMDS: [u32; 8] = [
    CMD_DP_QUERY, CMD_DP_QUERY_NEW, CMD_UPDATEDPS, CMD_HEARTBEAT,
    CMD_SESS_START, CMD_SESS_RESP, CMD_SESS_FINISH, CMD_LAN_EXT_STREAM,
];

const PREFIX_55AA: u32 = 0x0000_55AA;
const SUFFIX_55AA: u32 = 0x0000_AA55;
const PREFIX_6699: u32 = 0x0000_6699;
const SUFFIX_6699: u32 = 0x0000_9966;

// ------------------------------------------------------------------ erros
#[derive(Debug)]
pub enum TuyaError {
    Io(std::io::Error),
    /// Chave errada ou versão de protocolo errada.
    KeyOrVersion,
    /// A lâmpada pediu o modo "device22" (só 3.3).
    DataUnvalid,
    Protocol(String),
    Timeout,
    /// Nem abriu a conexão (lâmpada sem energia, fora do Wi-Fi ou outro IP).
    Unreachable,
}

impl fmt::Display for TuyaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TuyaError::Io(e) => write!(f, "network: {e}"),
            TuyaError::KeyOrVersion => write!(f, "Wrong local key or version."),
            TuyaError::DataUnvalid => write!(f, "the bulb refused the request (device22)"),
            TuyaError::Protocol(s) => write!(f, "protocol: {s}"),
            TuyaError::Timeout | TuyaError::Unreachable => write!(f, "The bulb didn't answer."),
        }
    }
}

impl std::error::Error for TuyaError {}

impl From<std::io::Error> for TuyaError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            ErrorKind::WouldBlock | ErrorKind::TimedOut => TuyaError::Timeout,
            _ => TuyaError::Io(e),
        }
    }
}

pub type Result<T> = std::result::Result<T, TuyaError>;

// ------------------------------------------------------------------ cripto
pub fn ecb_encrypt(key: &[u8; 16], data: &[u8], pad: bool) -> Vec<u8> {
    let mut buf = data.to_vec();
    if pad {
        let n = 16 - (buf.len() % 16);
        buf.extend(std::iter::repeat(n as u8).take(n));
    }
    let c = Aes128::new(GenericArray::from_slice(key));
    for chunk in buf.chunks_mut(16) {
        if chunk.len() == 16 {
            c.encrypt_block(GenericArray::from_mut_slice(chunk));
        }
    }
    buf
}

pub fn ecb_decrypt(key: &[u8; 16], data: &[u8], unpad: bool) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() % 16 != 0 {
        return Err(TuyaError::Protocol(format!("invalid AES length: {}", data.len())));
    }
    let mut buf = data.to_vec();
    let c = Aes128::new(GenericArray::from_slice(key));
    for chunk in buf.chunks_mut(16) {
        c.decrypt_block(GenericArray::from_mut_slice(chunk));
    }
    if unpad {
        let n = *buf.last().unwrap() as usize;
        if n == 0 || n > 16 || n > buf.len() {
            return Err(TuyaError::KeyOrVersion);
        }
        buf.truncate(buf.len() - n);
    }
    Ok(buf)
}

/// Retorna ciphertext || tag (16 bytes).
pub fn gcm_encrypt(key: &[u8; 16], iv: &[u8], aad: &[u8], data: &[u8]) -> Vec<u8> {
    let c = <Aes128Gcm as aes_gcm::KeyInit>::new_from_slice(key).expect("chave de 16 bytes");
    c.encrypt(Nonce::from_slice(iv), Payload { msg: data, aad }).expect("gcm encrypt")
}

pub fn gcm_decrypt(key: &[u8; 16], iv: &[u8], aad: &[u8], ct_and_tag: &[u8]) -> Result<Vec<u8>> {
    let c = <Aes128Gcm as aes_gcm::KeyInit>::new_from_slice(key).expect("chave de 16 bytes");
    c.decrypt(Nonce::from_slice(iv), Payload { msg: ct_and_tag, aad })
        .map_err(|_| TuyaError::KeyOrVersion)
}

pub fn hmac256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut m = <HmacSha256 as Mac>::new_from_slice(key).expect("hmac aceita qualquer chave");
    m.update(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&m.finalize().into_bytes());
    out
}

/// Chave usada nos broadcasts UDP de descoberta.
pub fn udp_key() -> [u8; 16] {
    let mut k = [0u8; 16];
    k.copy_from_slice(&Md5::digest(b"yGAdlopoPVldABfn"));
    k
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

// ------------------------------------------------------------------ frames
pub fn pack_55aa(seq: u32, cmd: u32, payload: &[u8], hmac_key: Option<&[u8]>) -> Vec<u8> {
    let end_len = if hmac_key.is_some() { 36 } else { 8 };
    let mut buf = Vec::with_capacity(16 + payload.len() + end_len);
    buf.extend_from_slice(&PREFIX_55AA.to_be_bytes());
    buf.extend_from_slice(&seq.to_be_bytes());
    buf.extend_from_slice(&cmd.to_be_bytes());
    buf.extend_from_slice(&((payload.len() + end_len) as u32).to_be_bytes());
    buf.extend_from_slice(payload);
    match hmac_key {
        Some(k) => {
            let h = hmac256(k, &buf);
            buf.extend_from_slice(&h);
        }
        None => {
            let c = crc32fast::hash(&buf);
            buf.extend_from_slice(&c.to_be_bytes());
        }
    }
    buf.extend_from_slice(&SUFFIX_55AA.to_be_bytes());
    buf
}

pub fn pack_6699(seq: u32, cmd: u32, raw: &[u8], key: &[u8; 16], iv: &[u8; 12]) -> Vec<u8> {
    let len = (12 + raw.len() + 16) as u32;
    let mut buf = Vec::with_capacity(18 + len as usize + 4);
    buf.extend_from_slice(&PREFIX_6699.to_be_bytes());
    buf.extend_from_slice(&0u16.to_be_bytes());
    buf.extend_from_slice(&seq.to_be_bytes());
    buf.extend_from_slice(&cmd.to_be_bytes());
    buf.extend_from_slice(&len.to_be_bytes());
    let enc = gcm_encrypt(key, iv, &buf[4..18], raw);
    buf.extend_from_slice(iv);
    buf.extend_from_slice(&enc);
    buf.extend_from_slice(&SUFFIX_6699.to_be_bytes());
    buf
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub prefix: u32,
    pub seqno: u32,
    pub cmd: u32,
    pub data: Vec<u8>,
}

/// Procura um frame completo no início do buffer. Descarta lixo antes do prefixo.
/// Retorna Ok(None) se ainda faltam bytes.
pub fn take_frame(buf: &mut Vec<u8>) -> Result<Option<Frame>> {
    loop {
        if buf.len() < 4 {
            return Ok(None);
        }
        let p = be32(&buf[0..4]);
        if p != PREFIX_55AA && p != PREFIX_6699 {
            // pula até o próximo possível prefixo
            let next = (1..buf.len().saturating_sub(3))
                .find(|&i| matches!(be32(&buf[i..i + 4]), PREFIX_55AA | PREFIX_6699));
            match next {
                Some(i) => {
                    buf.drain(..i);
                    continue;
                }
                None => {
                    let keep = buf.len().min(3);
                    let cut = buf.len() - keep;
                    buf.drain(..cut);
                    return Ok(None);
                }
            }
        }
        let (hdr, total) = if p == PREFIX_55AA {
            if buf.len() < 16 {
                return Ok(None);
            }
            (16usize, 16 + be32(&buf[12..16]) as usize)
        } else {
            if buf.len() < 18 {
                return Ok(None);
            }
            (18usize, 18 + be32(&buf[14..18]) as usize + 4)
        };
        if total > 64 * 1024 || total < hdr + 8 {
            buf.drain(..4); // frame corrompido
            continue;
        }
        if buf.len() < total {
            return Ok(None);
        }
        let data: Vec<u8> = buf.drain(..total).collect();
        let (seqno, cmd) = if p == PREFIX_55AA {
            (be32(&data[4..8]), be32(&data[8..12]))
        } else {
            (be32(&data[6..10]), be32(&data[10..14]))
        };
        return Ok(Some(Frame { prefix: p, seqno, cmd, data }));
    }
}

/// Remove o retcode (4 bytes, 0x00000000/0x00000001) do começo, quando existir.
fn strip_retcode(p: &[u8]) -> &[u8] {
    if p.len() >= 4 && p[0] == 0 && p[1] == 0 && p[2] == 0 && p[3] <= 1 {
        &p[4..]
    } else {
        p
    }
}

/// Abre um frame e devolve o payload (sem retcode). Para 6699 já decriptado.
pub fn open_frame(f: &Frame, key: Option<&[u8; 16]>) -> Result<Vec<u8>> {
    let d = &f.data;
    if f.prefix == PREFIX_55AA {
        let end_len = if key.is_some() { 36 } else { 8 };
        if d.len() < 16 + end_len {
            return Ok(Vec::new());
        }
        let body = &d[16..d.len() - end_len];
        if let Some(k) = key {
            let want = hmac256(k, &d[..d.len() - end_len]);
            if want[..] != d[d.len() - end_len..d.len() - 4] {
                return Err(TuyaError::KeyOrVersion);
            }
        }
        Ok(strip_retcode(body).to_vec())
    } else {
        let k = key.ok_or_else(|| TuyaError::Protocol("frame 6699 sem chave".into()))?;
        if d.len() < 18 + 12 + 16 + 4 {
            return Err(TuyaError::Protocol("frame 6699 curto".into()));
        }
        let iv = &d[18..30];
        let ct_tag = &d[30..d.len() - 4];
        let plain = gcm_decrypt(k, iv, &d[4..18], ct_tag)?;
        Ok(strip_retcode(&plain).to_vec())
    }
}

/// Acha o JSON dentro de um texto (ignora lixo/NULs antes e depois).
pub fn extract_json(bytes: &[u8]) -> Option<Value> {
    let s = bytes.iter().position(|&b| b == b'{')?;
    let e = bytes.iter().rposition(|&b| b == b'}')?;
    if e < s {
        return None;
    }
    serde_json::from_slice(&bytes[s..=e]).ok()
}

/// Pega o mapa de DPS de uma resposta ({"dps":..} ou {"data":{"dps":..}}).
pub fn dps_of(v: &Value) -> Option<Map<String, Value>> {
    if let Some(m) = v.get("dps").and_then(|d| d.as_object()) {
        return Some(m.clone());
    }
    v.get("data").and_then(|d| d.get("dps")).and_then(|d| d.as_object()).cloned()
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

// ------------------------------------------------------------------ versão
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    V33,
    V34,
    V35,
}

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        match s.trim() {
            "3.3" | "3.2" => Some(Version::V33),
            "3.4" => Some(Version::V34),
            "3.5" => Some(Version::V35),
            _ => None,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Version::V33 => "3.3",
            Version::V34 => "3.4",
            Version::V35 => "3.5",
        }
    }
    fn header(&self) -> [u8; 15] {
        let mut h = [0u8; 15];
        h[..3].copy_from_slice(self.as_str().as_bytes());
        h
    }
    pub const ALL: [Version; 3] = [Version::V35, Version::V34, Version::V33];
}

// ------------------------------------------------------------------ device
pub struct Device {
    pub id: String,
    pub addr: SocketAddr,
    pub version: Version,
    key: [u8; 16],
    session: [u8; 16],
    stream: Option<TcpStream>,
    buf: Vec<u8>,
    seq: u32,
    device22: bool,
    pub timeout: Duration,
    /// Texto das últimas respostas da lâmpada (para o log de diagnóstico).
    pub last_reply: String,
}

pub fn parse_key(key: &str) -> Result<[u8; 16]> {
    let b = key.trim().as_bytes();
    if b.len() != 16 {
        return Err(TuyaError::Protocol(format!(
            "a Local Key tem que ter 16 caracteres (tem {})",
            b.len()
        )));
    }
    let mut k = [0u8; 16];
    k.copy_from_slice(b);
    Ok(k)
}

impl Device {
    pub fn new(id: &str, ip: IpAddr, port: u16, local_key: &str, version: Version) -> Result<Device> {
        let key = parse_key(local_key)?;
        Ok(Device {
            id: id.trim().to_string(),
            addr: SocketAddr::new(ip, port),
            version,
            key,
            session: key,
            stream: None,
            buf: Vec::with_capacity(1024),
            seq: 1,
            device22: false,
            timeout: Duration::from_millis(2500),
            last_reply: String::new(),
        })
    }

    pub fn is_connected(&self) -> bool {
        self.stream.is_some()
    }

    pub fn close(&mut self) {
        if let Some(s) = self.stream.take() {
            let _ = s.shutdown(std::net::Shutdown::Both);
        }
        self.buf.clear();
        self.session = self.key;
    }

    pub fn connect(&mut self) -> Result<()> {
        self.close();
        let s = TcpStream::connect_timeout(&self.addr, self.timeout).map_err(|_| TuyaError::Unreachable)?;
        s.set_nodelay(true)?;
        s.set_write_timeout(Some(self.timeout))?;
        self.stream = Some(s);
        self.seq = 1;
        if self.version != Version::V33 {
            if let Err(e) = self.negotiate() {
                self.close();
                return Err(e);
            }
        }
        Ok(())
    }

    // -------------------------------------------------- envio / recebimento
    fn encode(&mut self, cmd: u32, json: &[u8]) -> Vec<u8> {
        let header = !NO_HEADER_CMDS.contains(&cmd);
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        match self.version {
            Version::V33 => {
                let enc = ecb_encrypt(&self.key, json, true);
                let mut p = Vec::with_capacity(15 + enc.len());
                if header {
                    p.extend_from_slice(&self.version.header());
                }
                p.extend_from_slice(&enc);
                pack_55aa(seq, cmd, &p, None)
            }
            Version::V34 => {
                let mut raw = Vec::with_capacity(15 + json.len());
                if header {
                    raw.extend_from_slice(&self.version.header());
                }
                raw.extend_from_slice(json);
                let enc = ecb_encrypt(&self.session, &raw, true);
                let k = self.session;
                pack_55aa(seq, cmd, &enc, Some(&k[..]))
            }
            Version::V35 => {
                let mut raw = Vec::with_capacity(15 + json.len());
                if header {
                    raw.extend_from_slice(&self.version.header());
                }
                raw.extend_from_slice(json);
                let iv: [u8; 12] = rand::random();
                pack_6699(seq, cmd, &raw, &self.session, &iv)
            }
        }
    }

    fn send(&mut self, cmd: u32, json: &[u8]) -> Result<()> {
        let pkt = self.encode(cmd, json);
        let s = self.stream.as_mut().ok_or(TuyaError::Protocol("not connected".into()))?;
        if let Err(e) = s.write_all(&pkt) {
            self.close();
            return Err(e.into());
        }
        Ok(())
    }

    /// Lê o próximo frame (bloqueia até `deadline`).
    fn recv_frame(&mut self, deadline: Instant) -> Result<Frame> {
        loop {
            if let Some(f) = take_frame(&mut self.buf)? {
                return Ok(f);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(TuyaError::Timeout);
            }
            let s = self.stream.as_mut().ok_or(TuyaError::Protocol("not connected".into()))?;
            s.set_read_timeout(Some((deadline - now).max(Duration::from_millis(5))))?;
            let mut tmp = [0u8; 2048];
            match s.read(&mut tmp) {
                Ok(0) => {
                    self.close();
                    return Err(TuyaError::Io(std::io::Error::new(
                        ErrorKind::ConnectionAborted,
                        "the bulb closed the connection",
                    )));
                }
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Err(TuyaError::Timeout)
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.close();
                    return Err(e.into());
                }
            }
        }
    }

    /// Decodifica o payload (já sem retcode) de uma mensagem normal.
    fn decode(&self, f: &Frame) -> Result<Option<Value>> {
        let key = match self.version {
            Version::V33 => None,
            _ => Some(&self.session),
        };
        let mut p = open_frame(f, key)?;
        if p.is_empty() {
            return Ok(None);
        }
        let hdr = self.version.header();
        match self.version {
            Version::V33 => {
                if p.starts_with(&hdr[..3]) {
                    p.drain(..15.min(p.len()));
                }
                if p.first() != Some(&b'{') {
                    p = ecb_decrypt(&self.key, &p, true)?;
                }
            }
            Version::V34 => {
                p = ecb_decrypt(&self.session, &p, true)?;
                if p.starts_with(&hdr[..3]) {
                    p.drain(..15.min(p.len()));
                }
            }
            Version::V35 => {
                if p.starts_with(&hdr[..3]) {
                    p.drain(..15.min(p.len()));
                }
            }
        }
        if p.windows(12).any(|w| w == b"data unvalid") {
            return Err(TuyaError::DataUnvalid);
        }
        Ok(extract_json(&p))
    }

    fn negotiate(&mut self) -> Result<()> {
        self.session = self.key;
        let local: [u8; 16] = rand::random();
        self.send(CMD_SESS_START, &local)?;
        let deadline = Instant::now() + self.timeout;
        let resp = loop {
            let f = self.recv_frame(deadline)?;
            if f.cmd == CMD_SESS_RESP {
                break f;
            }
        };
        let mut p = open_frame(&resp, Some(&self.key))?;
        if self.version == Version::V34 {
            p = ecb_decrypt(&self.key, &p, true)?;
        }
        if p.len() < 48 {
            return Err(TuyaError::KeyOrVersion);
        }
        let mut remote = [0u8; 16];
        remote.copy_from_slice(&p[..16]);
        if hmac256(&self.key, &local)[..] != p[16..48] {
            return Err(TuyaError::KeyOrVersion);
        }
        let fin = hmac256(&self.key, &remote);
        self.send(CMD_SESS_FINISH, &fin)?;

        let mut x = [0u8; 16];
        for i in 0..16 {
            x[i] = local[i] ^ remote[i];
        }
        let sk = match self.version {
            Version::V34 => ecb_encrypt(&self.key, &x, false),
            _ => gcm_encrypt(&self.key, &local[..12], &[], &x),
        };
        self.session.copy_from_slice(&sk[..16]);
        Ok(())
    }

    fn ensure(&mut self) -> Result<()> {
        if self.stream.is_none() {
            self.connect()?;
        }
        Ok(())
    }

    // -------------------------------------------------- API
    fn status_payload(&self) -> (u32, Vec<u8>) {
        match self.version {
            Version::V33 if self.device22 => {
                let mut dps = Map::new();
                for k in ["1", "2", "3", "4", "5", "20", "21", "22", "23", "24", "25", "26"] {
                    dps.insert(k.into(), Value::Null);
                }
                let j = json!({"devId": self.id, "uid": self.id, "t": now_secs().to_string(), "dps": dps});
                (CMD_CONTROL_NEW, serde_json::to_vec(&j).unwrap())
            }
            Version::V33 => {
                let j = json!({"gwId": self.id, "devId": self.id, "uid": self.id, "t": now_secs().to_string()});
                (CMD_DP_QUERY, serde_json::to_vec(&j).unwrap())
            }
            _ => (CMD_DP_QUERY_NEW, b"{}".to_vec()),
        }
    }

    /// Lê o estado atual (mapa de DPS).
    pub fn status(&mut self) -> Result<Map<String, Value>> {
        let _ = self.drain();
        self.ensure()?;
        for attempt in 0..2 {
            let (cmd, payload) = self.status_payload();
            self.send(cmd, &payload)?;
            let deadline = Instant::now() + self.timeout;
            loop {
                let f = match self.recv_frame(deadline) {
                    Ok(f) => f,
                    Err(e) => {
                        self.close();
                        return Err(e);
                    }
                };
                match self.decode(&f) {
                    Ok(Some(v)) => {
                        if let Some(d) = dps_of(&v) {
                            return Ok(d);
                        }
                    }
                    Ok(None) => {}
                    Err(TuyaError::DataUnvalid) if self.version == Version::V33 && attempt == 0 => {
                        self.device22 = true;
                        break;
                    }
                    Err(e) => {
                        self.close();
                        return Err(e);
                    }
                }
            }
        }
        Err(TuyaError::Protocol("sem resposta de status".into()))
    }

    /// Manda DPS. Espera o "ok" da lâmpada; devolve o novo estado se ela mandar junto.
    pub fn set_dps(&mut self, dps: &Map<String, Value>) -> Result<Option<Map<String, Value>>> {
        let _ = self.drain();
        self.ensure()?;
        self.last_reply.clear();
        let (cmd, j) = match self.version {
            Version::V33 => (
                CMD_CONTROL,
                json!({"devId": self.id, "uid": self.id, "t": now_secs().to_string(), "dps": dps}),
            ),
            _ => (CMD_CONTROL_NEW, json!({"protocol": 5, "t": now_secs(), "data": {"dps": dps}})),
        };
        self.send(cmd, &serde_json::to_vec(&j).unwrap())?;
        let deadline = Instant::now() + self.timeout;
        let mut acked = false;
        loop {
            let left = if acked {
                Instant::now() + Duration::from_millis(150)
            } else {
                deadline
            };
            match self.recv_frame(left.min(deadline)) {
                Ok(f) => {
                    let cmd = f.cmd;
                    match self.decode(&f) {
                        Ok(Some(v)) => {
                            self.note(&format!("0x{cmd:02x} {v}"));
                            if let Some(e) = v.get("Err").or_else(|| v.get("Error")) {
                                return Err(TuyaError::Protocol(format!("the bulb refused: {e}")));
                            }
                            if let Some(d) = dps_of(&v) {
                                return Ok(Some(d));
                            }
                            acked = true;
                        }
                        Ok(None) => {
                            self.note(&format!("0x{cmd:02x} (vazio)"));
                            acked = true;
                        }
                        Err(TuyaError::DataUnvalid) => {
                            self.note(&format!("0x{cmd:02x} data unvalid"));
                            return Err(TuyaError::DataUnvalid);
                        }
                        Err(e) => {
                            self.note(&format!("0x{cmd:02x} erro ao abrir: {e}"));
                            self.close();
                            return Err(e);
                        }
                    }
                }
                Err(TuyaError::Timeout) if acked => return Ok(None),
                Err(e) => {
                    self.close();
                    return Err(e);
                }
            }
        }
    }

    fn note(&mut self, s: &str) {
        if !self.last_reply.is_empty() {
            self.last_reply.push_str(" | ");
        }
        let cut: String = s.chars().take(300).collect();
        self.last_reply.push_str(&cut);
    }

    /// Lê, sem bloquear, mensagens que a lâmpada mandou sozinha (mudanças de estado).
    pub fn drain(&mut self) -> Result<Option<Map<String, Value>>> {
        let Some(s) = self.stream.as_mut() else { return Ok(None) };
        s.set_nonblocking(true)?;
        let mut tmp = [0u8; 2048];
        let mut closed = false;
        loop {
            match s.read(&mut tmp) {
                Ok(0) => {
                    closed = true;
                    break;
                }
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    closed = true;
                    break;
                }
            }
        }
        if let Some(s) = self.stream.as_mut() {
            let _ = s.set_nonblocking(false);
        }
        let mut merged: Option<Map<String, Value>> = None;
        while let Some(f) = take_frame(&mut self.buf)? {
            if let Ok(Some(v)) = self.decode(&f) {
                if let Some(d) = dps_of(&v) {
                    merged.get_or_insert_with(Map::new).extend(d);
                }
            }
        }
        if closed {
            self.close();
        }
        Ok(merged)
    }

    pub fn heartbeat(&mut self) -> Result<()> {
        self.ensure()?;
        let j = json!({"gwId": self.id, "devId": self.id});
        self.send(CMD_HEARTBEAT, &serde_json::to_vec(&j).unwrap())?;
        let deadline = Instant::now() + self.timeout;
        loop {
            let f = self.recv_frame(deadline).map_err(|e| {
                self.close();
                e
            })?;
            if f.cmd == CMD_HEARTBEAT {
                return Ok(());
            }
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.close();
    }
}
