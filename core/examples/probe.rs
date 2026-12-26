//! Testa a conexão com uma lâmpada (real ou simulada).
//!   cargo run --example probe -- <ip> <porta> <id> <local_key> <versão|auto>
use luma_core::codec::{self, Kind, Light, Mode};
use luma_core::tuya::{Device, Version};
use std::net::IpAddr;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 6 {
        eprintln!("usage: probe <ip> <port> <id> <local_key> <version|auto>");
        std::process::exit(2);
    }
    let ip: IpAddr = a[1].parse().expect("ip");
    let port: u16 = a[2].parse().expect("port");
    let versions: Vec<Version> = match Version::parse(&a[5]) {
        Some(v) => vec![v],
        None => Version::ALL.to_vec(),
    };
    for v in versions {
        let mut d = Device::new(&a[3], ip, port, &a[4], v).expect("key");
        match d.status() {
            Ok(dps) => {
                println!("OK v{} status: {}", v.as_str(), serde_json::to_string(&dps).unwrap());
                let kind = codec::detect_kind(&dps).unwrap_or(Kind::B);
                let mut l = Light::default();
                codec::absorb(&mut l, kind, &dps);
                l.on = true;
                l.mode = Mode::Colour;
                l.h = 200.0;
                l.s = 0.9;
                l.v = 0.8;
                let r = d.set_dps(&codec::to_dps(&l, kind, false)).expect("set_dps");
                println!("SET ok, reply: {:?}", r.map(|m| serde_json::to_string(&m).unwrap()));
                let after = d.status().expect("status 2");
                println!("STATUS2 {}", serde_json::to_string(&after).unwrap());
                let mut l2 = Light::default();
                codec::absorb(&mut l2, kind, &after);
                assert_eq!(l2.mode, Mode::Colour, "mode did not change");
                assert!((l2.h - 200.0).abs() < 1.0, "color did not change");
                // várias seguidas na mesma conexão (como arrastar a roda de cor)
                for i in 0..20 {
                    l.h = (i * 17) as f64;
                    d.set_dps(&codec::to_dps(&l, kind, false)).expect("burst");
                }
                d.heartbeat().expect("heartbeat");
                println!("PASS v{}", v.as_str());
                return;
            }
            Err(e) => println!("failed v{}: {e}", v.as_str()),
        }
    }
    std::process::exit(1);
}
