//! Achar a lâmpada na rede local.
//!
//! 1. Escuta os broadcasts UDP que aparelhos Tuya mandam (portas 6666/6667/7000)
//!    e pede para os 3.5 se anunciarem (pacote 0x25 na porta 7000).
//! 2. Se o Firewall bloquear o UDP, varre a sub-rede procurando a porta TCP 6668.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;
use socket2::{Domain, Protocol, SockAddr, Socket, Type};

use crate::tuya::{self, ecb_decrypt, extract_json, take_frame, udp_key};

#[derive(Debug, Clone, Serialize)]
pub struct Found {
    pub id: String,
    pub ip: String,
    pub version: String,
}

fn bind_udp(port: u16) -> Option<UdpSocket> {
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    let _ = s.set_reuse_address(true);
    let _ = s.set_broadcast(true);
    let addr: SocketAddr = (Ipv4Addr::UNSPECIFIED, port).into();
    s.bind(&SockAddr::from(addr)).ok()?;
    let u: UdpSocket = s.into();
    u.set_read_timeout(Some(Duration::from_millis(250))).ok()?;
    Some(u)
}

/// IP desta máquina na rede local (o que o Windows usaria para sair).
pub fn local_ipv4() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// Decodifica um broadcast de aparelho Tuya.
pub fn parse_broadcast(pkt: &[u8]) -> Option<Found> {
    let key = udp_key();
    let mut buf = pkt.to_vec();
    let text: Vec<u8> = match take_frame(&mut buf).ok().flatten() {
        Some(f) if f.prefix == 0x55AA => {
            let body = tuya::open_frame(&f, None).ok()?;
            if body.first() == Some(&b'{') {
                body
            } else {
                ecb_decrypt(&key, &body, true).ok()?
            }
        }
        Some(f) => tuya::open_frame(&f, Some(&key)).ok()?,
        None => ecb_decrypt(&key, pkt, true).ok()?,
    };
    let v = extract_json(&text)?;
    if v.get("from").and_then(|x| x.as_str()) == Some("app") {
        return None; // nosso próprio pedido
    }
    let id = v.get("gwId").or_else(|| v.get("devId"))?.as_str()?.to_string();
    let ip = v.get("ip")?.as_str()?.to_string();
    let version = match v.get("version") {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
        None => "3.3".into(),
    };
    Some(Found { id, ip, version })
}

fn devinfo_request(my_ip: &str) -> Vec<u8> {
    let body = serde_json::to_vec(&json!({"from": "app", "ip": my_ip})).unwrap();
    let iv: [u8; 12] = rand::random();
    tuya::pack_6699(0, tuya::CMD_REQ_DEVINFO, &body, &udp_key(), &iv)
}

/// Escuta broadcasts por até `timeout`. Para cedo se achar `want_id`.
pub fn listen(want_id: Option<&str>, timeout: Duration) -> Vec<Found> {
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<Found>();
    let mut handles = Vec::new();
    for port in [6666u16, 6667, 7000] {
        let Some(sock) = bind_udp(port) else { continue };
        let (tx, stop) = (tx.clone(), stop.clone());
        handles.push(thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while !stop.load(Ordering::Relaxed) {
                if let Ok((n, from)) = sock.recv_from(&mut buf) {
                    if let Some(mut f) = parse_broadcast(&buf[..n]) {
                        if f.ip.is_empty() || f.ip == "0.0.0.0" {
                            f.ip = from.ip().to_string();
                        }
                        let _ = tx.send(f);
                    }
                }
            }
        }));
    }
    drop(tx);

    // pede para aparelhos 3.5 se anunciarem
    let my_ip = local_ipv4().map(|i| i.to_string()).unwrap_or_default();
    let sender = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok();
    if let Some(s) = &sender {
        let _ = s.set_broadcast(true);
    }
    let req = devinfo_request(&my_ip);

    let start = Instant::now();
    let mut last_req: Option<Instant> = None;
    let mut found: HashMap<String, Found> = HashMap::new();
    while start.elapsed() < timeout {
        if last_req.map(|t| t.elapsed() > Duration::from_secs(2)).unwrap_or(true) {
            last_req = Some(Instant::now());
            if let Some(s) = &sender {
                let _ = s.send_to(&req, (Ipv4Addr::BROADCAST, 7000));
            }
        }
        if let Ok(f) = rx.recv_timeout(Duration::from_millis(200)) {
            let hit = want_id.map(|w| w == f.id).unwrap_or(false);
            found.insert(f.id.clone(), f);
            if hit {
                break;
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    for h in handles {
        let _ = h.join();
    }
    found.into_values().collect()
}

/// Varre a sub-rede /24 procurando quem tem a porta 6668 aberta.
pub fn sweep(port: u16) -> Vec<Ipv4Addr> {
    let Some(me) = local_ipv4() else { return Vec::new() };
    let o = me.octets();
    let (tx, rx) = mpsc::channel();
    let hosts: Vec<Ipv4Addr> = (1..=254u8).map(|i| Ipv4Addr::new(o[0], o[1], o[2], i)).filter(|ip| *ip != me).collect();
    for chunk in hosts.chunks(8) {
        let chunk = chunk.to_vec();
        let tx = tx.clone();
        thread::spawn(move || {
            for ip in chunk {
                let addr = SocketAddr::new(IpAddr::V4(ip), port);
                if TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok() {
                    let _ = tx.send(ip);
                }
            }
        });
    }
    drop(tx);
    let mut out: Vec<Ipv4Addr> = rx.iter().collect();
    out.sort();
    out
}
