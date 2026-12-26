//! Tradução entre "como a luz está" (cor, branco, cena) e os DPS da lâmpada Tuya.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Tipo de lâmpada Tuya. "B" = modelos novos (DPS 20-26), "A" = antigos (DPS 1-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Kind {
    A,
    #[default]
    B,
}

pub struct DpMap {
    pub switch: &'static str,
    pub mode: &'static str,
    pub bright: &'static str,
    pub temp: &'static str,
    pub colour: &'static str,
    pub scene: Option<&'static str>,
    pub bmin: f64,
    pub bmax: f64,
    pub tmax: f64,
}

pub fn dpmap(kind: Kind) -> DpMap {
    match kind {
        Kind::B => DpMap {
            switch: "20", mode: "21", bright: "22", temp: "23", colour: "24", scene: Some("25"),
            bmin: 10.0, bmax: 1000.0, tmax: 1000.0,
        },
        Kind::A => DpMap {
            switch: "1", mode: "2", bright: "3", temp: "4", colour: "5", scene: None,
            bmin: 25.0, bmax: 255.0, tmax: 255.0,
        },
    }
}

pub fn detect_kind(dps: &Map<String, Value>) -> Option<Kind> {
    if dps.contains_key("20") && dps.contains_key("21") {
        return Some(Kind::B);
    }
    if dps.contains_key("1") && dps.get("2").map(|v| v.is_string()).unwrap_or(false) {
        return Some(Kind::A);
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    White,
    Colour,
    Scene,
}

/// Estado da luz como a interface enxerga. h: 0-360, o resto 0-1.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Light {
    pub on: bool,
    pub mode: Mode,
    pub h: f64,
    pub s: f64,
    pub v: f64,
    pub bright: f64,
    pub temp: f64,
    pub scene: Option<String>,
}

impl Default for Light {
    fn default() -> Self {
        Light { on: false, mode: Mode::White, h: 30.0, s: 1.0, v: 1.0, bright: 1.0, temp: 0.5, scene: None }
    }
}

pub fn clamp01(x: f64) -> f64 {
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }
}

pub fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    let h = ((h % 360.0) + 360.0) % 360.0 / 60.0;
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

pub fn encode_colour(kind: Kind, h: f64, s: f64, v: f64) -> String {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let (s, v) = (clamp01(s), clamp01(v));
    match kind {
        Kind::B => format!(
            "{:04x}{:04x}{:04x}",
            (h.round() as u32) % 360,
            (s * 1000.0).round() as u32,
            (v * 1000.0).round() as u32
        ),
        Kind::A => {
            let (r, g, b) = hsv_to_rgb(h, s, v);
            format!(
                "{:02x}{:02x}{:02x}{:04x}{:02x}{:02x}",
                (r * 255.0) as u32, (g * 255.0) as u32, (b * 255.0) as u32,
                h as u32, (s * 255.0) as u32, (v * 255.0) as u32
            )
        }
    }
}

pub fn decode_colour(kind: Kind, hex: &str) -> Option<(f64, f64, f64)> {
    let p = |a: usize, b: usize| hex.get(a..b).and_then(|x| u32::from_str_radix(x, 16).ok());
    match kind {
        Kind::B if hex.len() >= 12 => Some((
            (p(0, 4)? % 360) as f64,
            p(4, 8)? as f64 / 1000.0,
            p(8, 12)? as f64 / 1000.0,
        )),
        _ if hex.len() >= 14 => Some((
            (p(6, 10)? % 360) as f64,
            p(10, 12)? as f64 / 255.0,
            p(12, 14)? as f64 / 255.0,
        )),
        _ => None,
    }
}

// --------------------------------------------------------------- cenas
// Unidade: vel(2) vel(2) modo(2: 00 fixo, 01 pulo, 02 degradê) + h(4) s(4) v(4) + brilho(4) temp(4)
fn gradient(idx: u8, hues: &[u32], speed: u8, s: u32, v: u32, mode: u8) -> String {
    let mut out = format!("{idx:02x}");
    for h in hues {
        out += &format!("{speed:02x}{speed:02x}{mode:02x}{h:04x}{s:04x}{v:04x}{:04x}{:04x}", 0, 0);
    }
    out
}

/// (id, nome, dados Type B)
pub fn scenes() -> Vec<(&'static str, &'static str, String)> {
    vec![
        ("noite", "Night", "000e0d0000000000000000c80000".into()),
        ("leitura", "Reading", "010e0d0000000000000003e801f4".into()),
        ("foco", "Focus", "020e0d0000000000000003e803e8".into()),
        ("relax", "Relax", "030e0d0000000000000001f401f4".into()),
        ("vela", "Candle", gradient(4, &[22, 30, 18, 28], 0x28, 1000, 700, 2)),
        ("por_do_sol", "Sunset", gradient(5, &[12, 28, 340, 300], 0x3c, 1000, 1000, 2)),
        ("oceano", "Ocean", gradient(5, &[190, 210, 230, 175], 0x3c, 1000, 1000, 2)),
        ("aurora", "Aurora", gradient(6, &[140, 165, 280, 200], 0x46, 1000, 1000, 2)),
        ("arco_iris", "Rainbow", gradient(7, &[0, 60, 120, 180, 240, 300], 0x46, 1000, 1000, 2)),
        ("festa", "Party", gradient(7, &[0, 120, 240, 300, 60, 180], 0x5a, 1000, 1000, 1)),
    ]
}

pub fn scene_data(id: &str) -> String {
    scenes().into_iter().find(|s| s.0 == id).map(|s| s.2).unwrap_or_else(|| scenes()[0].2.clone())
}

/// Cor aproximada de cada cena (para ícones).
pub fn scene_rgb(id: &str) -> (u8, u8, u8) {
    match id {
        "noite" => (180, 90, 30),
        "leitura" => (255, 225, 180),
        "foco" => (220, 232, 255),
        "relax" => (220, 150, 90),
        "vela" => (255, 140, 40),
        "por_do_sol" => (255, 110, 80),
        "oceano" => (40, 140, 255),
        "aurora" => (60, 220, 170),
        "arco_iris" => (200, 120, 255),
        "festa" => (255, 60, 140),
        _ => (255, 170, 90),
    }
}

/// Cor de um branco: 0 = quente (2700K) … 1 = frio (6500K).
pub fn white_rgb(t: f64) -> (u8, u8, u8) {
    let w = [255.0, 163.0, 81.0];
    let n = [255.0, 244.0, 230.0];
    let c = [188.0, 214.0, 255.0];
    let t = clamp01(t);
    let (a, b, k) = if t < 0.5 { (w, n, t * 2.0) } else { (n, c, (t - 0.5) * 2.0) };
    let f = |i: usize| (a[i] + (b[i] - a[i]) * k).round() as u8;
    (f(0), f(1), f(2))
}

fn scene_a(id: &str) -> &'static str {
    match id {
        "relax" | "leitura" | "vela" => "scene_2",
        "festa" | "aurora" => "scene_3",
        "arco_iris" | "oceano" | "por_do_sol" => "scene_4",
        _ => "scene_1",
    }
}

/// Monta os DPS a enviar. `power_only` = só liga/desliga, sem mexer na cor.
pub fn to_dps(l: &Light, kind: Kind, power_only: bool) -> Map<String, Value> {
    let m = dpmap(kind);
    let mut d = Map::new();
    d.insert(m.switch.into(), Value::Bool(l.on));
    if !l.on || power_only {
        return d;
    }
    match l.mode {
        Mode::Colour => {
            d.insert(m.mode.into(), "colour".into());
            d.insert(m.colour.into(), encode_colour(kind, l.h, l.s, l.v.max(0.01)).into());
        }
        Mode::White => {
            d.insert(m.mode.into(), "white".into());
            let b = (m.bmin + (m.bmax - m.bmin) * clamp01(l.bright)).round() as i64;
            d.insert(m.bright.into(), b.into());
            d.insert(m.temp.into(), ((m.tmax * clamp01(l.temp)).round() as i64).into());
        }
        Mode::Scene => {
            let id = l.scene.clone().unwrap_or_else(|| "noite".into());
            match m.scene {
                Some(sdp) => {
                    d.insert(m.mode.into(), "scene".into());
                    d.insert(sdp.into(), scene_data(&id).into());
                }
                None => {
                    d.insert(m.mode.into(), scene_a(&id).into());
                }
            }
        }
    }
    d
}

/// Atualiza o estado com o que a lâmpada informou.
pub fn absorb(l: &mut Light, kind: Kind, dps: &Map<String, Value>) {
    let m = dpmap(kind);
    if let Some(b) = dps.get(m.switch).and_then(|v| v.as_bool()) {
        l.on = b;
    }
    if let Some(s) = dps.get(m.mode).and_then(|v| v.as_str()) {
        l.mode = if s.starts_with("scene") {
            Mode::Scene
        } else if s == "colour" {
            Mode::Colour
        } else {
            Mode::White
        };
    }
    if let Some(b) = dps.get(m.bright).and_then(|v| v.as_f64()) {
        l.bright = clamp01((b - m.bmin) / (m.bmax - m.bmin));
    }
    if let Some(t) = dps.get(m.temp).and_then(|v| v.as_f64()) {
        l.temp = clamp01(t / m.tmax);
    }
    if let Some(hex) = dps.get(m.colour).and_then(|v| v.as_str()) {
        if let Some((h, s, v)) = decode_colour(kind, hex) {
            l.h = h;
            l.s = s;
            l.v = v;
        }
    }
    if let Some(sdp) = m.scene {
        if let Some(data) = dps.get(sdp).and_then(|v| v.as_str()) {
            if let Some(s) = scenes().into_iter().find(|s| s.2 == data) {
                l.scene = Some(s.0.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_matches_tinytuya() {
        // valores conferidos com tinytuya.BulbDevice
        assert_eq!(encode_colour(Kind::B, 0.0, 1.0, 1.0), "000003e803e8");
        assert_eq!(encode_colour(Kind::A, 120.0, 0.5, 0.3), "264c2600787f4c");
        let (h, s, v) = decode_colour(Kind::B, "0157032003e8").unwrap();
        assert_eq!((h, s, v), (343.0, 0.8, 1.0));
    }

    #[test]
    fn scenes_are_well_formed() {
        for (_, _, d) in scenes() {
            assert_eq!((d.len() - 2) % 26, 0, "{d}");
        }
        assert!(scene_data("arco_iris").starts_with("07464602000003e803e8"));
    }

    #[test]
    fn roundtrip_white() {
        let l = Light { on: true, mode: Mode::White, bright: 0.5, temp: 1.0, ..Default::default() };
        let d = to_dps(&l, Kind::B, false);
        assert_eq!(d["22"], 505);
        assert_eq!(d["23"], 1000);
        let mut back = Light::default();
        absorb(&mut back, Kind::B, &d);
        assert!((back.bright - 0.5).abs() < 0.01);
        assert_eq!(back.mode, Mode::White);
    }
}
