//! Thread que conversa com a lâmpada.
//!
//! A interface só manda "pedidos" (canal). A thread junta todos os pedidos que
//! chegaram (fica com o estado mais recente) e manda no ritmo que a lâmpada
//! aguenta — por isso arrastar a roda de cor fica liso e nada trava a janela.

use std::net::IpAddr;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use luma_core::cloud::Cloud;
use luma_core::codec::{self, Kind, Light, Mode};
use luma_core::discover;
use luma_core::tuya::{Device, TuyaError, Version, PORT};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::config::{self, Config, Preset};
use crate::lang::tr;
use crate::logf;

pub enum Cmd {
    Power(bool),
    Toggle,
    Colour { h: f64, s: f64, v: Option<f64> },
    White { bright: Option<f64>, temp: Option<f64> },
    Brightness(f64),
    Scene(String),
    Preset(Preset),
    Reconfigure,
    Stop,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Snapshot {
    #[serde(flatten)]
    pub light: Light,
    pub transport: Option<&'static str>,
    pub latency: Option<u32>,
    pub kind: Kind,
    pub error: String,
    pub configured: bool,
}

pub type OnState = Box<dyn Fn(&Snapshot) + Send + 'static>;

pub struct Controller {
    tx: Mutex<Sender<Cmd>>,
    snap: Arc<Mutex<Snapshot>>,
}

impl Controller {
    pub fn start(cfg: Arc<Mutex<Config>>, on_state: OnState) -> Controller {
        let (tx, rx) = channel();
        let c = cfg.lock().unwrap().clone();
        let snap = Arc::new(Mutex::new(Snapshot {
            light: Light::default(),
            transport: None,
            latency: None,
            kind: c.kind.unwrap_or_default(),
            error: String::new(),
            configured: is_configured(&c),
        }));
        let worker = Worker {
            cfg,
            rx,
            on_state,
            snap: snap.clone(),
            light: Light::default(),
            kind: c.kind.unwrap_or_default(),
            transport: Transport::None,
            latency: None,
            error: String::new(),
            last_local_try: None,
            last_discover: None,
            fails: 0,
            hold: false,
            schedule_key: None,
        };
        thread::Builder::new()
            .name("bulb".into())
            .spawn(move || worker.run())
            .expect("bulb thread");
        Controller { tx: Mutex::new(tx), snap }
    }

    pub fn send(&self, c: Cmd) {
        let _ = self.tx.lock().unwrap().send(c);
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snap.lock().unwrap().clone()
    }
}

fn is_configured(c: &Config) -> bool {
    !c.device_id.trim().is_empty() && (!c.local_key.trim().is_empty() || !c.sid.is_empty())
}

fn is_private(ip: &str) -> Option<IpAddr> {
    match ip.trim().parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) if v4.is_private() || v4.is_loopback() => Some(IpAddr::V4(v4)),
        _ => None,
    }
}

enum Transport {
    None,
    Local(Device),
    Cloud(Cloud),
}

impl Transport {
    fn name(&self) -> Option<&'static str> {
        match self {
            Transport::None => None,
            Transport::Local(_) => Some("local"),
            Transport::Cloud(_) => Some("cloud"),
        }
    }
}

struct Worker {
    cfg: Arc<Mutex<Config>>,
    rx: Receiver<Cmd>,
    on_state: OnState,
    snap: Arc<Mutex<Snapshot>>,
    light: Light,
    kind: Kind,
    transport: Transport,
    latency: Option<u32>,
    error: String,
    last_local_try: Option<Instant>,
    last_discover: Option<Instant>,
    fails: u32,
    /// Há um pedido do usuário ainda não confirmado: o estado lido da lâmpada
    /// NÃO pode sobrescrever a luz pedida (era isso que prendia na cena Noite).
    hold: bool,
    /// Troca de horário embutida no pedido em andamento (vale quando a lâmpada confirmar).
    schedule_key: Option<String>,
}

const RETRY_MIN: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(15);

#[derive(Default)]
struct Pending {
    power: bool,
    look: bool,
}

impl Worker {
    fn cfg(&self) -> Config {
        self.cfg.lock().unwrap().clone()
    }

    fn emit(&self) {
        let configured = is_configured(&self.cfg.lock().unwrap());
        let s = Snapshot {
            light: self.light.clone(),
            transport: self.transport.name(),
            latency: self.latency,
            kind: self.kind,
            error: tr(&self.error), // erros da nuvem e da lâmpada chegam em inglês
            configured,
        };
        let changed = {
            let mut cur = self.snap.lock().unwrap();
            let ch = *cur != s;
            *cur = s.clone();
            ch
        };
        if changed {
            (self.on_state)(&s);
        }
    }

    /// Aplica um pedido ao estado (otimista). Retorna false se for Stop.
    fn apply(&mut self, cmd: Cmd, p: &mut Pending, reconnect: &mut bool) -> bool {
        let l = &mut self.light;
        match cmd {
            Cmd::Power(on) => {
                l.on = on;
                p.power = true;
            }
            Cmd::Toggle => {
                l.on = !l.on;
                p.power = true;
            }
            Cmd::Colour { h, s, v } => {
                l.on = true;
                l.mode = Mode::Colour;
                l.h = h;
                l.s = codec::clamp01(s);
                if let Some(v) = v {
                    l.v = codec::clamp01(v).max(0.01);
                }
                p.look = true;
            }
            Cmd::White { bright, temp } => {
                l.on = true;
                l.mode = Mode::White;
                if let Some(b) = bright {
                    l.bright = codec::clamp01(b).max(0.01);
                }
                if let Some(t) = temp {
                    l.temp = codec::clamp01(t);
                }
                p.look = true;
            }
            Cmd::Brightness(x) => {
                let x = codec::clamp01(x).max(0.01);
                l.on = true;
                if l.mode == Mode::Colour {
                    l.v = x;
                } else {
                    l.mode = Mode::White;
                    l.bright = x;
                }
                p.look = true;
            }
            Cmd::Scene(id) => {
                l.on = true;
                l.mode = Mode::Scene;
                l.scene = Some(id);
                p.look = true;
            }
            Cmd::Preset(pr) => {
                set_look(l, &pr);
                p.look = true;
            }
            Cmd::Reconfigure => {
                self.error.clear(); // a mensagem antiga pode não valer mais
                *reconnect = true;
            }
            Cmd::Stop => return false,
        }
        true
    }

    fn run(mut self) {
        let mut reconnect = true;
        let mut last_poll = Instant::now();
        let mut last_drain = Instant::now();
        let mut last_retry = Instant::now();
        let mut pending = Pending::default();
        // depois de falhar, espera antes de insistir (um pedido novo zera a espera)
        let mut retry_at = Instant::now();
        let mut backoff = RETRY_MIN;
        let mut next_schedule = Instant::now();

        loop {
            if reconnect {
                reconnect = false;
                self.connect();
                last_poll = Instant::now();
                last_retry = Instant::now();
                self.emit();
            }

            // espera pedido (ou o tique de manutenção)
            let wait = if pending.power || pending.look {
                retry_at.saturating_duration_since(Instant::now())
            } else {
                Duration::from_millis(400)
            };
            let first = if wait.is_zero() {
                self.rx.try_recv().map_err(|_| RecvTimeoutError::Timeout)
            } else {
                self.rx.recv_timeout(wait)
            };
            match first {
                Ok(cmd) => {
                    if !self.apply(cmd, &mut pending, &mut reconnect) {
                        return;
                    }
                    // junta tudo que já estiver na fila
                    while let Ok(cmd) = self.rx.try_recv() {
                        if !self.apply(cmd, &mut pending, &mut reconnect) {
                            return;
                        }
                    }
                    if pending.power || pending.look {
                        self.schedule_on_request(&mut pending);
                        retry_at = Instant::now();
                        backoff = RETRY_MIN;
                    }
                    self.hold = pending.power || pending.look;
                    self.emit();
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if reconnect {
                continue;
            }

            if pending.power || pending.look {
                if matches!(self.transport, Transport::None) {
                    // sem conexão: tenta agora (o pedido fica guardado)
                    self.connect();
                    last_retry = Instant::now();
                    self.emit();
                    if matches!(self.transport, Transport::None) {
                        retry_at = Instant::now() + backoff;
                        backoff = (backoff * 2).min(RETRY_MAX);
                        continue;
                    }
                }
                let t0 = Instant::now();
                let power_only = pending.power && !pending.look;
                let dps = codec::to_dps(&self.light, self.kind, power_only);
                match self.send(&dps) {
                    Ok(()) => {
                        pending = Pending::default();
                        if let Some(key) = self.schedule_key.take() {
                            self.schedule_done(key);
                        }
                        backoff = RETRY_MIN;
                        self.hold = false;
                        self.latency = Some(t0.elapsed().as_millis() as u32);
                        self.fails = 0;
                        self.error.clear();
                    }
                    Err(e) => {
                        logf!("send failed: {e}");
                        self.error = e;
                        self.fails += 1;
                        if self.fails >= 2 {
                            self.fails = 0;
                            reconnect = true;
                            retry_at = Instant::now() + backoff;
                            backoff = (backoff * 2).min(RETRY_MAX);
                        }
                    }
                }
                self.emit();
                let gap = match self.transport {
                    Transport::Cloud(_) => Duration::from_millis(350),
                    _ => Duration::from_millis(30),
                };
                if let Some(rest) = gap.checked_sub(t0.elapsed()) {
                    thread::sleep(rest);
                }
                continue;
            }

            // ---- manutenção (sem pedidos pendentes)
            let mut got: Option<Map<String, Value>> = None;
            let mut err: Option<String> = None;
            let mut try_local_again = false;
            let mut changed = false;
            match &mut self.transport {
                Transport::Local(dev) => {
                    if last_drain.elapsed() > Duration::from_millis(800) {
                        last_drain = Instant::now();
                        match dev.drain() {
                            Ok(d) => got = d,
                            Err(_) => reconnect = true,
                        }
                        if !dev.is_connected() {
                            reconnect = true;
                        }
                    }
                    if !reconnect && last_poll.elapsed() > Duration::from_secs(8) {
                        last_poll = Instant::now();
                        changed = true;
                        match dev.status() {
                            Ok(d) => got = Some(d),
                            Err(e) => {
                                err = Some(e.to_string());
                                reconnect = true;
                            }
                        }
                    }
                }
                Transport::Cloud(cloud) => {
                    if last_poll.elapsed() > Duration::from_secs(10) {
                        last_poll = Instant::now();
                        changed = true;
                        let id = self.cfg.lock().unwrap().device_id.clone();
                        match cloud.get_dps(&id) {
                            Ok(d) => {
                                self.error.clear();
                                got = Some(d);
                            }
                            Err(e) => err = Some(e.to_string()),
                        }
                        try_local_again = true;
                    }
                }
                Transport::None => {
                    if last_retry.elapsed() > Duration::from_secs(15) {
                        last_retry = Instant::now();
                        reconnect = true;
                    }
                }
            }
            if let Some(d) = got {
                self.absorb(&d);
                self.fails = 0;
                changed = true;
            }
            if let Some(e) = err {
                self.error = e;
            }
            if try_local_again {
                // na nuvem: tenta voltar para o local (mais rápido) de tempos em tempos
                let c = self.cfg();
                let since = self.last_local_try.map(|t| t.elapsed()).unwrap_or(Duration::MAX);
                if wants_local(&c) {
                    let cloud_error = std::mem::take(&mut self.error);
                    let dev = match (is_private(&c.ip), Version::parse(&c.version)) {
                        (Some(_), _) if since >= Duration::from_secs(180) => self.connect_local(&c),
                        // rápido: só o endereço que já funcionou
                        (Some(ip), Some(v)) => self.try_device(&c, ip, &[v], 800),
                        _ => None,
                    };
                    self.error = cloud_error; // a sondagem local não conta como erro
                    if let Some(dev) = dev {
                        self.error.clear();
                        self.transport = Transport::Local(dev);
                        next_schedule = Instant::now(); // acabou de ganhar energia
                        changed = true;
                    }
                }
            }
            if !reconnect && Instant::now() >= next_schedule {
                next_schedule = Instant::now() + Duration::from_secs(1);
                match self.run_schedule() {
                    Ok(applied) => changed |= applied,
                    Err(e) => {
                        logf!("schedule: could not change now ({e})");
                        // na nuvem a lâmpada sem energia ainda aparece "ligada": sem pressa
                        let local = matches!(self.transport, Transport::Local(_));
                        next_schedule = Instant::now() + Duration::from_secs(if local { 5 } else { 60 });
                        reconnect = local;
                    }
                }
            }
            if changed {
                self.emit();
            }
        }
    }

    // ------------------------------------------------------------ horários
    /// Faz a troca do horário, se houver uma pendente e a lâmpada estiver acesa.
    /// Apagada ou sem energia, a troca espera ela acender: nunca liga sozinha.
    fn run_schedule(&mut self) -> Result<bool, String> {
        if !self.light.on || matches!(self.transport, Transport::None) {
            return Ok(false);
        }
        if self.cfg.lock().unwrap().schedule.due().is_none() {
            return Ok(false);
        }
        // confere na lâmpada: ela pode ter sido apagada por outro app há segundos
        let id = self.cfg.lock().unwrap().device_id.clone();
        let now = match &mut self.transport {
            Transport::Local(dev) => dev.status().map_err(|e| e.to_string())?,
            Transport::Cloud(c) => c.get_dps(&id).map_err(|e| e.to_string())?,
            Transport::None => return Ok(false),
        };
        self.absorb(&now);
        if !self.light.on {
            return Ok(true);
        }
        let due = self.cfg.lock().unwrap().schedule.due().map(|(k, p)| (k, p.clone()));
        let Some((key, preset)) = due else { return Ok(true) };
        let before = self.light.clone();
        set_look(&mut self.light, &preset);
        logf!("schedule: changing to \"{}\"", preset.name);
        let dps = codec::to_dps(&self.light, self.kind, false);
        if let Err(e) = self.send(&dps) {
            self.light = before;
            return Err(e);
        }
        if let Transport::Cloud(c) = &self.transport {
            // a nuvem aceita o pedido mesmo com a lâmpada sem energia: confere se mudou
            thread::sleep(Duration::from_millis(1500));
            let after = c.get_dps(&id).map_err(|e| e.to_string());
            if !after.as_ref().is_ok_and(|a| cloud_applied(&dps, &now, a)) {
                self.light = before;
                return Err(after.err().unwrap_or("the bulb did not confirm".into()));
            }
        }
        self.error.clear();
        self.schedule_done(key);
        Ok(true)
    }

    /// Pedido do usuário com uma troca de horário esperando: se ele só ligou a
    /// lâmpada, ela já acende na cor do horário; se escolheu uma luz, vale a dele.
    fn schedule_on_request(&mut self, p: &mut Pending) {
        self.schedule_key = None;
        if !self.light.on {
            return;
        }
        let due = self.cfg.lock().unwrap().schedule.due().map(|(k, pr)| (k, pr.clone()));
        let Some((key, preset)) = due else { return };
        if !p.look {
            set_look(&mut self.light, &preset);
            p.look = true;
        }
        self.schedule_key = Some(key);
    }

    fn schedule_done(&self, key: String) {
        let mut c = self.cfg.lock().unwrap();
        c.schedule.last = key;
        config::save(&c);
    }

    fn send(&mut self, dps: &Map<String, Value>) -> Result<(), String> {
        let id = self.cfg.lock().unwrap().device_id.clone();
        let mut lost_session = false;
        let kind = self.kind;
        logf!("-> {}", Value::Object(dps.clone()));
        let r = match &mut self.transport {
            Transport::Local(dev) => {
                let _ = dev.drain(); // o pedido do usuário manda
                let res = dev.set_dps(dps);
                logf!("   reply: {}", if dev.last_reply.is_empty() { "(none)" } else { &dev.last_reply });
                match res {
                    Ok(confirmed) => {
                        // a lâmpada não mandou o estado novo: confere lendo o status
                        let confirmed = match confirmed {
                            Some(d) => Some(d),
                            None => dev.status().ok(),
                        };
                        if let Some(d) = &confirmed {
                            logf!("   state after: {}", Value::Object(d.clone()));
                        }
                        if confirmed.map(|d| applied(dps, &d, kind)).unwrap_or(true) {
                            Ok(())
                        } else {
                            logf!("   ignored by the bulb; sending one DP at a time");
                            send_split(dev, dps)
                        }
                    }
                    Err(e) => {
                        logf!("   error: {e}");
                        if dps.len() > 1 && dev.is_connected() {
                            logf!("   trying one DP at a time");
                            send_split(dev, dps)
                        } else {
                            Err(e.to_string())
                        }
                    }
                }
            }
            Transport::Cloud(c) => c.set_dps(&id, dps).map_err(|e| {
                lost_session = e.session_invalid();
                logf!("   error (cloud): {e}");
                e.to_string()
            }),
            Transport::None => Err("Not connected".into()),
        };
        if lost_session {
            let mut g = self.cfg.lock().unwrap();
            g.sid.clear();
            config::save(&g);
        }
        r
    }

    fn absorb(&mut self, dps: &Map<String, Value>) {
        if let Some(k) = codec::detect_kind(dps) {
            if k != self.kind {
                self.kind = k;
                let mut c = self.cfg.lock().unwrap();
                c.kind = Some(k);
                config::save(&c);
            }
        }
        if self.hold {
            logf!("   (bulb state ignored: a request is pending) {}", Value::Object(dps.clone()));
            return;
        }
        codec::absorb(&mut self.light, self.kind, dps);
    }

    // ------------------------------------------------------------ conexão
    fn connect(&mut self) {
        self.transport = Transport::None;
        let c = self.cfg();
        if c.device_id.trim().is_empty() {
            self.error = tr("Set up your bulb to get started.");
            return;
        }
        if wants_local(&c) {
            if let Some(dev) = self.connect_local(&c) {
                self.transport = Transport::Local(dev);
                self.error.clear();
                return;
            }
        }
        if wants_cloud(&c) {
            let cloud = Cloud::new(Some(c.sid.clone()));
            match cloud.get_dps(&c.device_id) {
                Ok(d) => {
                    self.absorb(&d);
                    self.transport = Transport::Cloud(cloud);
                    self.error.clear();
                    return;
                }
                Err(e) => {
                    if e.session_invalid() {
                        let mut g = self.cfg.lock().unwrap();
                        g.sid.clear();
                        config::save(&g);
                    }
                    self.error = e.to_string();
                }
            }
        }
        if self.error.is_empty() {
            self.error = if !wants_local(&c) && !wants_cloud(&c) {
                tr("The local key is missing. Sign in or type it in Manual.")
            } else {
                tr("Couldn't find the bulb on your network. Is the PC on the same Wi-Fi?")
            };
        }
    }

    fn try_device(&mut self, c: &Config, ip: IpAddr, versions: &[Version], timeout_ms: u64) -> Option<Device> {
        for &v in versions {
            let mut dev = match Device::new(&c.device_id, ip, PORT, &c.local_key, v) {
                Ok(d) => d,
                Err(e) => {
                    self.error = e.to_string();
                    return None;
                }
            };
            dev.timeout = Duration::from_millis(timeout_ms);
            let t0 = Instant::now();
            match dev.status() {
                Ok(dps) => {
                    logf!("connected to {ip} v{} | status: {}", v.as_str(), Value::Object(dps.clone()));
                    dev.timeout = Duration::from_millis(2500);
                    self.latency = Some(t0.elapsed().as_millis() as u32);
                    self.absorb(&dps);
                    let mut g = self.cfg.lock().unwrap();
                    if g.ip != ip.to_string() || g.version != v.as_str() {
                        g.ip = ip.to_string();
                        g.version = v.as_str().to_string();
                        config::save(&g);
                    }
                    return Some(dev);
                }
                Err(TuyaError::KeyOrVersion) => {
                    logf!("{ip} v{}: wrong key or version", v.as_str());
                    self.error = tr("Wrong local key or version.")
                }
                Err(TuyaError::Unreachable) => {
                    // ninguém nesse endereço: trocar de versão não adianta
                    logf!("{ip}: no answer");
                    self.error = tr("The bulb didn't answer at {ip}.").replace("{ip}", &ip.to_string());
                    return None;
                }
                Err(e) => {
                    logf!("{ip} v{}: {e}", v.as_str());
                    self.error = tr("The bulb didn't answer at {ip}.").replace("{ip}", &ip.to_string())
                }
            }
        }
        None
    }

    fn connect_local(&mut self, c: &Config) -> Option<Device> {
        self.last_local_try = Some(Instant::now());
        let mut versions: Vec<Version> = Version::parse(&c.version).into_iter().collect();

        // 1) IP salvo
        if let Some(ip) = is_private(&c.ip) {
            let mut vs = versions.clone();
            vs.extend(Version::ALL.iter().filter(|v| !versions.contains(v)));
            if let Some(d) = self.try_device(c, ip, &vs, 2000) {
                return Some(d);
            }
        }

        // 2) procurar na rede (no máximo a cada 3 min)
        let since = self.last_discover.map(|t| t.elapsed()).unwrap_or(Duration::MAX);
        if since < Duration::from_secs(180) {
            return None;
        }
        self.last_discover = Some(Instant::now());
        self.error = tr("Looking for the bulb on your network…");
        self.emit();

        let found = discover::listen(Some(&c.device_id), Duration::from_secs(6));
        if let Some(f) = found.iter().find(|f| f.id == c.device_id) {
            if let Some(v) = Version::parse(&f.version) {
                versions.retain(|x| *x != v);
                versions.insert(0, v);
            }
            if let Ok(ip) = f.ip.parse::<IpAddr>() {
                let mut vs = versions.clone();
                vs.extend(Version::ALL.iter().filter(|v| !versions.contains(v)));
                if let Some(d) = self.try_device(c, ip, &vs, 2000) {
                    return Some(d);
                }
            }
        }

        // 3) Firewall bloqueando UDP: varre a sub-rede na porta 6668
        let mut vs = versions.clone();
        vs.extend(Version::ALL.iter().filter(|v| !versions.contains(v)));
        for ip in discover::sweep(PORT) {
            if let Some(d) = self.try_device(c, IpAddr::V4(ip), &vs, 1200) {
                return Some(d);
            }
        }
        self.error = tr("Couldn't find the bulb on your network. Is the PC on the same Wi-Fi?");
        None
    }
}

/// Põe a luz de uma predefinição no estado.
fn set_look(l: &mut Light, pr: &Preset) {
    l.on = true;
    match pr.kind.as_str() {
        "white" => {
            l.mode = Mode::White;
            l.bright = codec::clamp01(pr.bright).max(0.01);
            l.temp = codec::clamp01(pr.temp);
        }
        "scene" => {
            l.mode = Mode::Scene;
            l.scene = pr.scene.clone().or(Some("noite".into()));
        }
        _ => {
            l.mode = Mode::Colour;
            l.h = pr.h;
            l.s = codec::clamp01(pr.s);
            l.v = codec::clamp01(pr.v).max(0.01);
        }
    }
}

fn wants_local(c: &Config) -> bool {
    !c.device_id.is_empty() && c.local_key.trim().len() == 16 && (c.mode == "auto" || c.mode == "local")
}

fn wants_cloud(c: &Config) -> bool {
    !c.sid.is_empty() && (c.mode == "auto" || c.mode == "cloud")
}

/// A lâmpada aplicou o pedido? Confere liga/desliga e o modo.
fn applied(sent: &Map<String, Value>, now: &Map<String, Value>, kind: Kind) -> bool {
    let m = codec::dpmap(kind);
    for key in [m.switch, m.mode] {
        if let (Some(a), Some(b)) = (sent.get(key), now.get(key)) {
            let same = match (a.as_str(), b.as_str()) {
                // "scene" e "scene_1".. contam como cena
                (Some(x), Some(y)) => x == y || (x.starts_with("scene") && y.starts_with("scene")),
                _ => a == b,
            };
            if !same {
                return false;
            }
        }
    }
    true
}

/// Pela nuvem: tudo ficou como pedido, ou pelo menos saiu do que era antes
/// (a lâmpada pode arredondar um valor).
fn cloud_applied(sent: &Map<String, Value>, before: &Map<String, Value>, after: &Map<String, Value>) -> bool {
    let same = |a: &Value, b: &Value| match (a.as_str(), b.as_str()) {
        (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
        _ => a == b,
    };
    sent.iter().all(|(k, v)| {
        after.get(k).is_some_and(|a| same(a, v) || before.get(k).is_some_and(|b| !same(a, b)))
    })
}

/// Plano B: algumas lâmpadas só aceitam um DP por comando.
fn send_split(dev: &mut Device, dps: &Map<String, Value>) -> Result<(), String> {
    let mut last = Ok(());
    for (k, v) in dps {
        let mut one = Map::new();
        one.insert(k.clone(), v.clone());
        let r = dev.set_dps(&one);
        logf!("   -> {{\"{k}\":{v}}} reply: {}", if dev.last_reply.is_empty() { "(none)" } else { &dev.last_reply });
        if let Err(e) = r {
            last = Err(e.to_string());
        }
        thread::sleep(Duration::from_millis(80));
    }
    last
}
