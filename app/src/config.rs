//! Configuração e predefinições salvas em %APPDATA%\Luma\config.json

use luma_core::codec::{self, Kind};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::lang;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preset {
    pub id: String,
    pub name: String,
    /// "colour" | "white" | "scene"
    pub kind: String,
    pub h: f64,
    pub s: f64,
    pub v: f64,
    pub bright: f64,
    pub temp: f64,
    pub scene: Option<String>,
}

impl Default for Preset {
    fn default() -> Self {
        Preset {
            id: String::new(),
            name: "Light".into(),
            kind: "colour".into(),
            h: 30.0,
            s: 1.0,
            v: 1.0,
            bright: 1.0,
            temp: 0.5,
            scene: None,
        }
    }
}

impl Preset {
    fn colour(id: &str, name: &str, h: f64, s: f64) -> Preset {
        Preset { id: id.into(), name: name.into(), kind: "colour".into(), h, s, ..Default::default() }
    }
    fn white(id: &str, name: &str, bright: f64, temp: f64) -> Preset {
        Preset { id: id.into(), name: name.into(), kind: "white".into(), bright, temp, ..Default::default() }
    }
    fn scene(id: &str, name: &str, scene: &str) -> Preset {
        Preset { id: id.into(), name: name.into(), kind: "scene".into(), scene: Some(scene.into()), ..Default::default() }
    }

    /// Cor representativa (ícones do menu e da interface).
    pub fn rgb(&self) -> (u8, u8, u8) {
        match self.kind.as_str() {
            "white" => codec::white_rgb(self.temp),
            "scene" => codec::scene_rgb(self.scene.as_deref().unwrap_or("noite")),
            _ => {
                let (r, g, b) = codec::hsv_to_rgb(self.h, self.s, 1.0);
                ((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
            }
        }
    }
}

pub fn default_presets() -> Vec<Preset> {
    vec![
        Preset::colour("laranja", "Orange", 28.0, 0.85),
        Preset::colour("azul", "Blue", 210.0, 0.9),
        Preset::colour("roxo", "Purple", 275.0, 0.8),
        Preset::colour("rosa", "Pink", 330.0, 0.75),
        Preset::colour("verde", "Green", 140.0, 0.7),
        Preset::white("quente", "Warm white", 1.0, 0.12),
        Preset::white("frio", "Cool white", 1.0, 0.9),
        Preset::scene("noite", "Night", "noite"),
        Preset::scene("por_do_sol", "Sunset", "por_do_sol"),
    ]
}

/// "A partir de tal hora, esta luz."
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ScheduleItem {
    pub id: String,
    /// Minutos desde a meia-noite (0..1440).
    pub minute: u16,
    /// Cópia da luz: continua valendo mesmo se a predefinição for excluída.
    pub light: Preset,
    /// Predefinição de origem; se ela mudar, a cópia acompanha.
    pub preset: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Schedule {
    pub on: bool,
    pub items: Vec<ScheduleItem>,
    /// Última troca já feita (ou dispensada pelo usuário), para não repetir.
    pub last: String,
}

impl Default for Schedule {
    fn default() -> Self {
        // desligado; serve de exemplo pronto para editar
        let item = |id: &str, minute, light: Preset| ScheduleItem {
            id: id.into(),
            minute,
            preset: Some(light.id.clone()),
            light,
        };
        Schedule {
            on: false,
            items: vec![
                item("manha", 7 * 60, Preset::white("frio", "Cool white", 1.0, 0.9)),
                item("noite", 19 * 60, Preset::white("quente", "Warm white", 1.0, 0.12)),
            ],
            last: String::new(),
        }
    }
}

impl Schedule {
    /// Troca que vale agora e ainda não foi feita: `(chave para `last`, luz)`.
    pub fn due(&self) -> Option<(String, &Preset)> {
        let (minute, day) = now();
        self.due_at(minute, day)
    }

    fn due_at(&self, minute: u16, day: i64) -> Option<(String, &Preset)> {
        if !self.on {
            return None;
        }
        let starts: Vec<u16> = self.items.iter().map(|i| i.minute).collect();
        let (i, day) = luma_core::schedule::active(&starts, minute, day)?;
        let (it, l) = (&self.items[i], &self.items[i].light);
        // a luz entra na chave: trocar a cor do horário atual aplica na hora
        let key = format!(
            "{}|{day}|{}|{}|{},{},{},{},{}|{}",
            it.id, it.minute, l.kind, l.h, l.s, l.v, l.bright, l.temp, l.scene.as_deref().unwrap_or("")
        );
        (key != self.last).then_some((key, l))
    }

    /// Liga ou desliga. Ao ligar, a cor do horário atual entra na hora.
    pub fn set_on(&mut self, on: bool) {
        if on && !self.on {
            self.last.clear();
        }
        self.on = on;
    }

    /// Cria ou altera um horário (o `id` decide).
    pub fn save_item(&mut self, item: ScheduleItem) {
        let (minute, day) = now();
        self.save_item_at(item, minute, day);
    }

    fn save_item_at(&mut self, item: ScheduleItem, minute: u16, day: i64) {
        let pending = self.due_at(minute, day).is_some();
        let old = self.items.iter().position(|i| i.id == item.id).map(|i| self.items.remove(i));
        // já começou hoje, ou é o que está valendo desde ontem e trocou de cor
        let recolour = old.is_some_and(|o| o.light != item.light);
        let applies = item.minute <= minute || recolour;
        let id = item.id.clone();
        self.items.push(item);
        self.items.sort_by_key(|i| i.minute);
        self.settle(pending, applies.then_some(id.as_str()), minute, day);
    }

    pub fn delete_item(&mut self, id: &str) {
        let (minute, day) = now();
        self.delete_item_at(id, minute, day);
    }

    fn delete_item_at(&mut self, id: &str, minute: u16, day: i64) {
        let pending = self.due_at(minute, day).is_some();
        self.items.retain(|i| i.id != id);
        self.settle(pending, None, minute, day);
    }

    /// Depois de editar a lista, outro horário pode passar a ser "o atual". Ele já
    /// teve a vez dele: só troca a luz se foi ele o editado ou se já havia troca esperando.
    fn settle(&mut self, pending: bool, edited: Option<&str>, minute: u16, day: i64) {
        if pending {
            return;
        }
        let Some((key, _)) = self.due_at(minute, day) else { return };
        if edited != key.split('|').next() {
            self.last = key;
        }
    }

    /// Acompanha mudanças nas predefinições. Devolve se algo mudou.
    pub fn sync(&mut self, presets: &[Preset]) -> bool {
        let mut changed = false;
        for it in &mut self.items {
            let Some(p) = presets.iter().find(|p| Some(&p.id) == it.preset.as_ref()) else { continue };
            if it.light != *p {
                it.light = p.clone();
                changed = true;
            }
        }
        changed
    }
}

/// (minuto do dia, dia) no horário do PC.
fn now() -> (u16, i64) {
    use chrono::{Datelike, Timelike};
    let t = chrono::Local::now();
    ((t.hour() * 60 + t.minute()) as u16, t.num_days_from_ce() as i64)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub device_id: String,
    pub device_name: String,
    pub local_key: String,
    /// IP local (192.168.x.x). Vazio = procurar sozinho.
    pub ip: String,
    /// "3.3" / "3.4" / "3.5" — vazio = descobrir sozinho
    pub version: String,
    pub kind: Option<Kind>,
    /// "auto" | "local" | "cloud"
    pub mode: String,
    pub email: String,
    /// Sessão da conta Positivo (a senha NÃO é salva).
    pub sid: String,
    pub on_top: bool,
    /// "" = idioma do sistema
    pub language: String,
    pub presets: Vec<Preset>,
    pub schedule: Schedule,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            device_id: String::new(),
            device_name: String::new(),
            local_key: String::new(),
            ip: String::new(),
            version: String::new(),
            kind: None,
            mode: "auto".into(),
            email: String::new(),
            sid: String::new(),
            on_top: false,
            language: String::new(),
            presets: default_presets(),
            schedule: Schedule::default(),
        }
    }
}

fn dir() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir());
    base.join("Luma")
}

pub fn path() -> PathBuf {
    dir().join("config.json")
}

pub fn load() -> Config {
    let mut c: Config = std::fs::read(path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    lang::apply(&mut c);
    c.schedule.sync(&c.presets);
    c
}

pub fn save(cfg: &Config) {
    let _ = std::fs::create_dir_all(dir());
    let tmp = dir().join("config.json.tmp");
    if let Ok(data) = serde_json::to_vec_pretty(cfg) {
        if std::fs::write(&tmp, data).is_ok() {
            let _ = std::fs::rename(&tmp, path());
        }
    }
}

pub fn new_id() -> String {
    let n: u64 = rand::random();
    format!("p{n:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_gets_a_schedule_turned_off() {
        let c: Config = serde_json::from_str(r#"{"device_id":"x","presets":[]}"#).unwrap();
        assert!(!c.schedule.on);
        assert_eq!(c.schedule.items.len(), 2);
        assert!(c.schedule.due().is_none());
    }

    #[test]
    fn changes_once_per_period() {
        let mut s = Schedule { on: true, ..Default::default() };
        let (key, l) = s.due_at(20 * 60, 5).map(|(k, l)| (k, l.id.clone())).unwrap();
        assert_eq!(l, "quente");
        s.last = key;
        assert!(s.due_at(23 * 60, 5).is_none());
        assert!(s.due_at(3 * 60, 6).is_none()); // madrugada: mesmo período
        assert_eq!(s.due_at(7 * 60, 6).unwrap().1.id, "frio");
        assert_eq!(s.due_at(19 * 60, 6).unwrap().1.id, "quente"); // noite seguinte
    }

    #[test]
    fn new_color_for_the_current_time_applies_again() {
        let mut s = Schedule { on: true, ..Default::default() };
        s.last = s.due_at(20 * 60, 5).unwrap().0;
        let mut p = s.items[1].light.clone();
        p.name = "Outro nome".into();
        assert!(s.sync(&[p.clone()]));
        assert!(s.due_at(20 * 60, 5).is_none(), "só o nome mudou");
        p.temp = 0.3;
        assert!(s.sync(&[p]));
        assert!(s.due_at(20 * 60, 5).is_some());
    }

    /// 07:00 e 19:00, com a troca do momento já feita.
    fn settled(minute: u16) -> Schedule {
        let mut s = Schedule { on: true, ..Default::default() };
        s.last = s.due_at(minute, 5).unwrap().0;
        s
    }
    fn item(id: &str, minute: u16, temp: f64) -> ScheduleItem {
        ScheduleItem { id: id.into(), minute, light: Preset::white("x", "X", 1.0, temp), preset: None }
    }

    #[test]
    fn turning_on_applies_the_current_time() {
        let mut s = settled(20 * 60);
        s.set_on(false);
        assert!(s.due_at(20 * 60, 5).is_none());
        s.set_on(true);
        assert!(s.due_at(20 * 60, 5).is_some());
    }

    #[test]
    fn deleting_or_delaying_does_not_repeat_the_previous() {
        let mut s = settled(20 * 60);
        s.delete_item_at("noite", 20 * 60, 5);
        assert!(s.due_at(20 * 60, 5).is_none());

        let mut s = settled(20 * 60);
        s.save_item_at(item("noite", 22 * 60, 0.12), 20 * 60, 5);
        assert!(s.due_at(20 * 60, 5).is_none());
        assert!(s.due_at(22 * 60, 5).is_some(), "mas troca às 22:00");
    }

    #[test]
    fn later_time_waits() {
        let mut s = settled(3 * 60); // madrugada: vale a noite de ontem
        s.save_item_at(item("novo", 23 * 60, 0.5), 3 * 60, 5);
        assert!(s.due_at(3 * 60, 5).is_none());
        assert!(s.due_at(23 * 60, 5).is_some());
    }

    #[test]
    fn editing_the_current_or_adding_a_started_one_applies() {
        let mut s = settled(3 * 60);
        s.save_item_at(item("noite", 19 * 60, 0.4), 3 * 60, 5);
        assert!(s.due_at(3 * 60, 5).is_some());

        let mut s = settled(20 * 60);
        s.save_item_at(item("novo", 19 * 60 + 30, 0.4), 20 * 60, 5);
        assert!(s.due_at(20 * 60, 5).is_some());
    }

    #[test]
    fn editing_keeps_a_pending_change() {
        let mut s = Schedule { on: true, ..Default::default() };
        s.delete_item_at("manha", 20 * 60, 5);
        assert!(s.due_at(20 * 60, 5).is_some());
    }
}
