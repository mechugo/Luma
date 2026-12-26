//! Idioma dos textos que saem do Rust (bandeja, mensagens de erro, nomes prontos).
//! O inglês é a base; as traduções vêm da mesma tabela da interface (ui/locales.js).

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use crate::config::{Config, Preset};

type Table = HashMap<String, HashMap<String, String>>;

/// Predefinições de fábrica: o nome acompanha o idioma enquanto não for mudado.
const BUILTIN: [(&str, &str); 9] = [
    ("laranja", "Orange"),
    ("azul", "Blue"),
    ("roxo", "Purple"),
    ("rosa", "Pink"),
    ("verde", "Green"),
    ("quente", "Warm white"),
    ("frio", "Cool white"),
    ("noite", "Night"),
    ("por_do_sol", "Sunset"),
];

static CURRENT: RwLock<String> = RwLock::new(String::new());

fn table() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let js = include_str!("../ui/locales.js");
        let json = js.find('{').zip(js.rfind('}')).map(|(a, b)| &js[a..=b]).unwrap_or("{}");
        serde_json::from_str(json).unwrap_or_default()
    })
}

/// "" (seguir o sistema) ou um código -> idioma que o app tem; na dúvida, inglês.
fn resolve(choice: &str, system: Option<String>) -> String {
    let want = if choice.is_empty() { system.unwrap_or_default() } else { choice.to_string() };
    let code = want.split(['-', '_']).next().unwrap_or("").to_lowercase();
    if table().contains_key(&code) { code } else { "en".into() }
}

/// Aplica o idioma escolhido na configuração, inclusive nos nomes de fábrica.
pub fn apply(c: &mut Config) {
    *CURRENT.write().unwrap() = resolve(&c.language, sys_locale::get_locale());
    let lights = c.schedule.items.iter_mut().map(|i| &mut i.light);
    for p in c.presets.iter_mut().chain(lights) {
        localize(p, &current());
    }
}

pub fn current() -> String {
    CURRENT.read().unwrap().clone()
}

/// Só troca o nome se ele ainda for o de fábrica, em qualquer idioma.
fn localize(p: &mut Preset, lang: &str) {
    let Some((_, key)) = BUILTIN.iter().find(|(id, _)| *id == p.id) else { return };
    if p.name == *key || table().values().any(|t| t.get(*key) == Some(&p.name)) {
        p.name = get(lang, key);
    }
}

fn get(lang: &str, key: &str) -> String {
    table().get(lang).and_then(|t| t.get(key)).cloned().unwrap_or_else(|| key.to_string())
}

/// Traduz um texto; sem tradução, devolve ele mesmo.
pub fn tr(key: &str) -> String {
    get(&current(), key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_have_the_same_texts() {
        let t = table();
        assert_eq!(t.len(), 9);
        let mut keys: Vec<_> = t["pt"].keys().collect();
        keys.sort();
        for (lang, texts) in t {
            let mut k: Vec<_> = texts.keys().collect();
            k.sort();
            assert_eq!(k, keys, "{lang}");
        }
        for (_, key) in BUILTIN {
            assert!(t["pt"].contains_key(key), "{key}");
        }
    }

    #[test]
    fn picks_the_language() {
        let sys = |s: &str| Some(s.to_string());
        assert_eq!(resolve("", sys("pt-BR")), "pt");
        assert_eq!(resolve("", sys("zh-Hans-CN")), "zh");
        assert_eq!(resolve("", sys("nl-NL")), "en");
        assert_eq!(resolve("", None), "en");
        assert_eq!(resolve("en", sys("pt-BR")), "en");
    }

    #[test]
    fn only_factory_names_follow_the_language() {
        let mut p = Preset { id: "por_do_sol".into(), name: "Pôr do sol".into(), ..Default::default() };
        localize(&mut p, "en");
        assert_eq!(p.name, "Sunset");
        localize(&mut p, "de");
        assert_eq!(p.name, "Sonnenuntergang");
        p.name = "Sala".into();
        localize(&mut p, "en");
        assert_eq!(p.name, "Sala");
    }
}
