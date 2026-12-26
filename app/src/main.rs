// Sem janela de console no Windows (versão final)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod controller;
mod icons;
mod lang;
mod log;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use luma_core::cloud::{Cloud, CloudDevice};
use luma_core::codec::{self, Mode};
use luma_core::discover;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::menu::{IconMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::ManagerExt;

use config::{Config, Preset, Schedule, ScheduleItem};
use controller::{Cmd, Controller, Snapshot};
use lang::tr;

pub struct AppState {
    ctl: Controller,
    cfg: Arc<Mutex<Config>>,
    tray_look: Mutex<(bool, Option<(u8, u8, u8)>, String)>,
}

static FLYOUT_HIDDEN_AT: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

// ======================================================================
// Janelas
// ======================================================================
static CREATING_MAIN: AtomicBool = AtomicBool::new(false);

/// Mostra a janela principal. Se ela não existir, cria numa thread separada:
/// no Windows, criar janela dentro de um comando síncrono ou de um evento da
/// bandeja trava a thread principal (problema conhecido do WebView2).
fn open_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    if CREATING_MAIN.swap(true, Ordering::SeqCst) {
        return; // já está sendo criada
    }
    let app = app.clone();
    std::thread::spawn(move || {
        build_main(&app);
        CREATING_MAIN.store(false, Ordering::SeqCst);
        // garantia: se a página não avisar que carregou, mostra mesmo assim
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if let Some(w) = app.get_webview_window("main") {
            if !w.is_visible().unwrap_or(true) {
                let _ = w.show();
                let _ = w.set_focus();
            }
        }
    });
}

fn build_main(app: &AppHandle) {
    let on_top = app.state::<AppState>().cfg.lock().unwrap().on_top;
    let _ = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Luma")
        .inner_size(400.0, 780.0)
        .min_inner_size(360.0, 620.0)
        .decorations(true) // barra de título normal do Windows (minimizar, maximizar, fechar)
        .theme(Some(tauri::Theme::Dark))
        .background_color(tauri::window::Color(11, 11, 15, 255))
        .resizable(true)
        .always_on_top(on_top)
        .disable_drag_drop_handler() // sem isso o Windows bloqueia arrastar as predefinições
        .visible(false) // aparece quando a página termina de carregar (sem flash branco)
        .center()
        .build();
}

fn build_flyout(app: &AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    let w = WebviewWindowBuilder::new(app, "flyout", WebviewUrl::App("flyout.html".into()))
        .title("Luma")
        .inner_size(340.0, 480.0)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .shadow(false)
        .transparent(true)
        .visible(false)
        .focused(false)
        .build()?;
    let handle = app.clone();
    w.on_window_event(move |e| {
        if let WindowEvent::Focused(false) = e {
            if let Some(f) = handle.get_webview_window("flyout") {
                if f.is_visible().unwrap_or(false) {
                    let _ = f.hide();
                    FLYOUT_HIDDEN_AT.store(now_ms(), Ordering::Relaxed);
                }
            }
        }
    });
    Ok(w)
}

fn toggle_flyout(app: &AppHandle, cursor: PhysicalPosition<f64>) {
    let w = match app.get_webview_window("flyout") {
        Some(w) => w,
        None => {
            let app = app.clone();
            std::thread::spawn(move || {
                if let Ok(w) = build_flyout(&app) {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            });
            return;
        }
    };
    if w.is_visible().unwrap_or(false) {
        let _ = w.hide();
        FLYOUT_HIDDEN_AT.store(now_ms(), Ordering::Relaxed);
        return;
    }
    // o clique no ícone tirou o foco do flyout e ele acabou de fechar: não reabrir
    if now_ms().saturating_sub(FLYOUT_HIDDEN_AT.load(Ordering::Relaxed)) < 350 {
        return;
    }
    let size = w.outer_size().unwrap_or(tauri::PhysicalSize::new(340, 480));
    let (fw, fh) = (size.width as f64, size.height as f64);
    let mon = w
        .monitor_from_point(cursor.x, cursor.y)
        .ok()
        .flatten()
        .or_else(|| w.primary_monitor().ok().flatten());
    let (mut x, mut y) = (cursor.x - fw / 2.0, cursor.y - fh - 16.0);
    if let Some(m) = mon {
        let scale = m.scale_factor();
        let (mx, my) = (m.position().x as f64, m.position().y as f64);
        let (mw, mh) = (m.size().width as f64, m.size().height as f64);
        let margin = 12.0 * scale;
        let taskbar = 48.0 * scale;
        x = x.clamp(mx + margin, mx + mw - fw - margin);
        if cursor.y > my + mh / 2.0 {
            y = my + mh - taskbar - fh - margin; // barra de tarefas embaixo
        } else {
            y = my + taskbar + margin; // barra em cima
        }
    }
    let _ = w.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    let _ = w.show();
    let _ = w.set_focus();
    let _ = w.emit("flyout-open", ());
}

// ======================================================================
// Bandeja
// ======================================================================
fn light_rgb(s: &Snapshot) -> Option<(u8, u8, u8)> {
    if !s.light.on {
        return None;
    }
    Some(match s.light.mode {
        Mode::Colour => {
            let (r, g, b) = codec::hsv_to_rgb(s.light.h, s.light.s, 1.0);
            ((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
        }
        Mode::White => codec::white_rgb(s.light.temp),
        Mode::Scene => codec::scene_rgb(s.light.scene.as_deref().unwrap_or("noite")),
    })
}

fn build_menu(app: &AppHandle, cfg: &Config, on: bool) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::new(app)?;
    let label = tr(if on { "Turn off" } else { "Turn on" });
    menu.append(&MenuItem::with_id(app, "toggle", label, true, None::<&str>)?)?;
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    if cfg.presets.is_empty() {
        menu.append(&MenuItem::with_id(app, "none", tr("No presets"), false, None::<&str>)?)?;
    }
    for p in &cfg.presets {
        let item = IconMenuItem::with_id(
            app,
            format!("p:{}", p.id),
            &p.name,
            true,
            Some(icons::dot(p.rgb())),
            None::<&str>,
        )?;
        menu.append(&item)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(app, "open", tr("Open Luma"), true, None::<&str>)?)?;
    menu.append(&MenuItem::with_id(app, "quit", tr("Quit"), true, None::<&str>)?)?;
    Ok(menu)
}

fn refresh_menu(app: &AppHandle) {
    let st = app.state::<AppState>();
    let on = st.ctl.snapshot().light.on;
    let cfg = st.cfg.lock().unwrap().clone();
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("main"), build_menu(app, &cfg, on)) {
        let _ = tray.set_menu(Some(menu));
    }
}

/// Atualiza ícone, dica e menu da bandeja quando algo relevante muda.
fn sync_tray(app: &AppHandle, s: &Snapshot) {
    let Some(st) = app.try_state::<AppState>() else { return };
    let rgb = light_rgb(s);
    let tip = format!(
        "Luma · {} · {}",
        tr(if s.light.on { "On" } else { "Off" }),
        tr(match s.transport {
            Some("local") => "Local network",
            Some("cloud") => "Cloud",
            _ => "Not connected",
        })
    );
    let Some(tray) = app.tray_by_id("main") else { return };
    let (icon_changed, menu_changed, tip_changed) = {
        let mut look = st.tray_look.lock().unwrap();
        let r = (look.1 != rgb, look.0 != s.light.on, look.2 != tip);
        *look = (s.light.on, rgb, tip.clone());
        r
    };
    if icon_changed {
        let _ = tray.set_icon(Some(icons::tray(rgb)));
    }
    if tip_changed {
        let _ = tray.set_tooltip(Some(&tip));
    }
    if menu_changed {
        refresh_menu(app);
    }
}

fn on_menu(app: &AppHandle, id: &str) {
    let st = app.state::<AppState>();
    match id {
        "toggle" => st.ctl.send(Cmd::Toggle),
        "open" => open_main(app),
        "quit" => quit_app(app),
        other => {
            if let Some(pid) = other.strip_prefix("p:") {
                let p = st.cfg.lock().unwrap().presets.iter().find(|p| p.id == pid).cloned();
                if let Some(p) = p {
                    st.ctl.send(Cmd::Preset(p));
                }
            }
        }
    }
}

fn presets_changed(app: &AppHandle) {
    let st = app.state::<AppState>();
    let (presets, schedule) = {
        let mut guard = st.cfg.lock().unwrap();
        let c = &mut *guard;
        let synced = c.schedule.sync(&c.presets);
        config::save(c);
        (c.presets.clone(), synced.then(|| c.schedule.clone()))
    };
    let _ = app.emit("presets", &presets);
    if let Some(s) = schedule {
        let _ = app.emit("schedule", &s);
    }
    refresh_menu(app);
}

// ======================================================================
// Comandos chamados pela interface
// ======================================================================
#[derive(Serialize, Clone)]
struct PublicCfg {
    device_id: String,
    device_name: String,
    local_key: String,
    ip: String,
    version: String,
    mode: String,
    email: String,
    logged_in: bool,
    on_top: bool,
    autostart: bool,
    /// Escolha do usuário ("" = sistema) e o idioma que vale.
    language: String,
    locale: String,
}

fn public_cfg(app: &AppHandle, c: &Config) -> PublicCfg {
    PublicCfg {
        device_id: c.device_id.clone(),
        device_name: c.device_name.clone(),
        local_key: c.local_key.clone(),
        ip: c.ip.clone(),
        version: c.version.clone(),
        mode: c.mode.clone(),
        email: c.email.clone(),
        logged_in: !c.sid.is_empty(),
        on_top: c.on_top,
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        language: c.language.clone(),
        locale: lang::current(),
    }
}

#[tauri::command]
fn ui_ready(window: tauri::WebviewWindow) {
    if window.label() == "main" {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[tauri::command]
fn get_all(app: AppHandle, st: State<'_, AppState>) -> Value {
    let c = st.cfg.lock().unwrap().clone();
    json!({
        "state": st.ctl.snapshot(),
        "config": public_cfg(&app, &c),
        "presets": c.presets,
        "schedule": c.schedule,
        "scenes": codec::scenes().iter().map(|s| json!({"id": s.0, "name": s.1})).collect::<Vec<_>>(),
    })
}

#[tauri::command]
fn power(st: State<'_, AppState>, on: bool) {
    st.ctl.send(Cmd::Power(on));
}

#[tauri::command]
fn toggle(st: State<'_, AppState>) {
    st.ctl.send(Cmd::Toggle);
}

#[tauri::command]
fn colour(st: State<'_, AppState>, h: f64, s: f64, v: Option<f64>) {
    st.ctl.send(Cmd::Colour { h, s, v });
}

#[tauri::command]
fn white(st: State<'_, AppState>, bright: Option<f64>, temp: Option<f64>) {
    st.ctl.send(Cmd::White { bright, temp });
}

#[tauri::command]
fn brightness(st: State<'_, AppState>, x: f64) {
    st.ctl.send(Cmd::Brightness(x));
}

#[tauri::command]
fn scene(st: State<'_, AppState>, id: String) {
    st.ctl.send(Cmd::Scene(id));
}

#[tauri::command]
fn apply_preset(st: State<'_, AppState>, id: String) {
    let p = st.cfg.lock().unwrap().presets.iter().find(|p| p.id == id).cloned();
    if let Some(p) = p {
        st.ctl.send(Cmd::Preset(p));
    }
}

fn preset_from_light(l: &codec::Light, id: String, name: &str) -> Preset {
    let mut p = Preset { id, name: name.trim().to_string(), ..Default::default() };
    if p.name.is_empty() {
        p.name = tr("My light");
    }
    let r2 = |x: f64| (x * 100.0).round() / 100.0;
    match l.mode {
        Mode::Colour => {
            p.kind = "colour".into();
            p.h = l.h.round();
            p.s = r2(l.s);
            p.v = r2(l.v);
        }
        Mode::White => {
            p.kind = "white".into();
            p.bright = r2(l.bright);
            p.temp = r2(l.temp);
        }
        Mode::Scene => {
            p.kind = "scene".into();
            p.scene = l.scene.clone();
        }
    }
    p
}

/// Salva a luz atual como predefinição.
#[tauri::command]
fn add_preset(app: AppHandle, st: State<'_, AppState>, name: String) -> Vec<Preset> {
    let p = preset_from_light(&st.ctl.snapshot().light, config::new_id(), &name);
    st.cfg.lock().unwrap().presets.push(p);
    presets_changed(&app);
    st.cfg.lock().unwrap().presets.clone()
}

#[tauri::command]
fn rename_preset(app: AppHandle, st: State<'_, AppState>, id: String, name: String) -> Vec<Preset> {
    {
        let mut c = st.cfg.lock().unwrap();
        if let Some(p) = c.presets.iter_mut().find(|p| p.id == id) {
            let n = name.trim();
            if !n.is_empty() {
                p.name = n.to_string();
            }
        }
    }
    presets_changed(&app);
    st.cfg.lock().unwrap().presets.clone()
}

/// Troca a luz de uma predefinição pela luz atual (mantém o nome).
#[tauri::command]
fn update_preset_light(app: AppHandle, st: State<'_, AppState>, id: String) -> Vec<Preset> {
    let light = st.ctl.snapshot().light;
    {
        let mut c = st.cfg.lock().unwrap();
        if let Some(p) = c.presets.iter_mut().find(|p| p.id == id) {
            *p = preset_from_light(&light, id.clone(), &p.name.clone());
        }
    }
    presets_changed(&app);
    st.cfg.lock().unwrap().presets.clone()
}

#[tauri::command]
fn delete_preset(app: AppHandle, st: State<'_, AppState>, id: String) -> Vec<Preset> {
    st.cfg.lock().unwrap().presets.retain(|p| p.id != id);
    presets_changed(&app);
    st.cfg.lock().unwrap().presets.clone()
}

#[tauri::command]
fn reorder_presets(app: AppHandle, st: State<'_, AppState>, ids: Vec<String>) -> Vec<Preset> {
    {
        let mut c = st.cfg.lock().unwrap();
        let mut out: Vec<Preset> = ids
            .iter()
            .filter_map(|id| c.presets.iter().find(|p| &p.id == id).cloned())
            .collect();
        for p in &c.presets {
            if !ids.contains(&p.id) {
                out.push(p.clone());
            }
        }
        c.presets = out;
    }
    presets_changed(&app);
    st.cfg.lock().unwrap().presets.clone()
}

#[tauri::command]
fn reset_presets(app: AppHandle, st: State<'_, AppState>) -> Vec<Preset> {
    {
        let mut c = st.cfg.lock().unwrap();
        c.presets = config::default_presets();
        lang::apply(&mut c);
    }
    presets_changed(&app);
    st.cfg.lock().unwrap().presets.clone()
}

// ---------------------------------------------------------- horários
#[tauri::command]
fn schedule_on(st: State<'_, AppState>, on: bool) -> Schedule {
    let mut c = st.cfg.lock().unwrap();
    c.schedule.set_on(on);
    config::save(&c);
    c.schedule.clone()
}

/// Cria (`id` vazio) ou altera um horário. Com `preset`, usa a luz dela.
#[tauri::command]
fn schedule_save(
    st: State<'_, AppState>,
    id: Option<String>,
    minute: u16,
    light: Preset,
    preset: Option<String>,
) -> Result<Schedule, String> {
    if minute >= luma_core::schedule::DAY {
        return Err(tr("Invalid time."));
    }
    let mut guard = st.cfg.lock().unwrap();
    let c = &mut *guard;
    if c.schedule.items.iter().any(|i| i.minute == minute && Some(&i.id) != id.as_ref()) {
        return Err(tr("There is already a color at this time."));
    }
    let linked = c.presets.iter().find(|p| Some(&p.id) == preset.as_ref()).cloned();
    let item = ScheduleItem {
        id: id.unwrap_or_else(config::new_id),
        minute,
        preset: linked.as_ref().map(|p| p.id.clone()),
        light: linked.unwrap_or(light),
    };
    c.schedule.save_item(item);
    config::save(c);
    Ok(c.schedule.clone())
}

#[tauri::command]
fn schedule_delete(st: State<'_, AppState>, id: String) -> Schedule {
    let mut c = st.cfg.lock().unwrap();
    c.schedule.delete_item(&id);
    config::save(&c);
    c.schedule.clone()
}

// ---------------------------------------------------------- janela
#[tauri::command]
async fn close_main(window: tauri::WebviewWindow) {
    // destrói a janela (libera memória); o app continua na bandeja
    let _ = window.destroy();
}

#[tauri::command]
async fn minimize_main(window: tauri::WebviewWindow) {
    let _ = window.minimize();
}

#[tauri::command]
fn set_pin(app: AppHandle, st: State<'_, AppState>, on: bool) -> bool {
    {
        let mut c = st.cfg.lock().unwrap();
        c.on_top = on;
        config::save(&c);
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_always_on_top(on);
    }
    on
}

#[tauri::command]
async fn open_main_window(app: AppHandle) {
    if let Some(f) = app.get_webview_window("flyout") {
        let _ = f.hide();
    }
    open_main(&app);
}

#[tauri::command]
async fn hide_flyout(app: AppHandle) {
    if let Some(f) = app.get_webview_window("flyout") {
        let _ = f.hide();
        FLYOUT_HIDDEN_AT.store(now_ms(), Ordering::Relaxed);
    }
}

fn quit_app(app: &AppHandle) {
    if let Some(st) = app.try_state::<AppState>() {
        st.ctl.send(Cmd::Stop);
    }
    // garantia: se algo segurar o encerramento, fecha o processo mesmo assim
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(1200));
        std::process::exit(0);
    });
    app.exit(0);
}

#[tauri::command]
async fn quit(app: AppHandle) {
    quit_app(&app);
}

#[tauri::command]
fn set_autostart(app: AppHandle, on: bool) -> bool {
    let al = app.autolaunch();
    let _ = if on { al.enable() } else { al.disable() };
    al.is_enabled().unwrap_or(false)
}

// ---------------------------------------------------------- configuração
/// `language` vazio = seguir o idioma do sistema.
#[tauri::command]
fn set_language(app: AppHandle, st: State<'_, AppState>, language: String) -> PublicCfg {
    let c = {
        let mut c = st.cfg.lock().unwrap();
        c.language = language;
        lang::apply(&mut c);
        config::save(&c);
        c.clone()
    };
    let public = public_cfg(&app, &c);
    let _ = app.emit("config", &public);
    let _ = app.emit("schedule", &c.schedule);
    presets_changed(&app);
    let snap = st.ctl.snapshot();
    sync_tray(&app, &snap);
    if !snap.error.is_empty() {
        st.ctl.send(Cmd::Reconfigure); // a mensagem na tela ainda está no idioma antigo
    }
    public
}

#[derive(Deserialize)]
struct ManualData {
    device_id: String,
    local_key: String,
    ip: String,
    version: String,
    mode: String,
}

#[tauri::command]
fn save_manual(app: AppHandle, st: State<'_, AppState>, data: ManualData) -> PublicCfg {
    let c = {
        let mut c = st.cfg.lock().unwrap();
        c.device_id = data.device_id.trim().to_string();
        c.local_key = data.local_key.trim().to_string();
        c.ip = data.ip.trim().to_string();
        c.version = if data.version == "auto" { String::new() } else { data.version };
        c.mode = if data.mode.is_empty() { "auto".into() } else { data.mode };
        config::save(&c);
        c.clone()
    };
    st.ctl.send(Cmd::Reconfigure);
    public_cfg(&app, &c)
}

#[tauri::command]
async fn login(app: AppHandle, email: String, password: String) -> Result<Vec<CloudDevice>, String> {
    let (sid, devices) = tauri::async_runtime::spawn_blocking(move || {
        let mut cloud = Cloud::new(None);
        let sid = cloud.login(&email, &password).map_err(|e| tr(&e.to_string()))?;
        let devs = cloud.list_devices().map_err(|e| tr(&e.to_string()))?;
        Ok::<_, String>(((sid, email), devs))
    })
    .await
    .map_err(|e| e.to_string())??;
    let st = app.state::<AppState>();
    {
        let mut c = st.cfg.lock().unwrap();
        c.sid = sid.0;
        c.email = sid.1.trim().to_lowercase();
        config::save(&c);
    }
    st.ctl.send(Cmd::Reconfigure);
    Ok(devices)
}

#[tauri::command]
fn logout(app: AppHandle, st: State<'_, AppState>) -> PublicCfg {
    let c = {
        let mut c = st.cfg.lock().unwrap();
        c.sid.clear();
        config::save(&c);
        c.clone()
    };
    st.ctl.send(Cmd::Reconfigure);
    public_cfg(&app, &c)
}

#[tauri::command]
fn pick_device(app: AppHandle, st: State<'_, AppState>, dev: CloudDevice) -> PublicCfg {
    let c = {
        let mut c = st.cfg.lock().unwrap();
        if dev.id != c.device_id {
            c.ip.clear();
            c.version.clear();
            c.kind = None;
        }
        c.device_id = dev.id.clone();
        c.device_name = dev.name.clone();
        if let Some(k) = dev.key.clone() {
            c.local_key = k;
        }
        config::save(&c);
        c.clone()
    };
    st.ctl.send(Cmd::Reconfigure);
    let _ = app.emit("config", public_cfg(&app, &c));
    public_cfg(&app, &c)
}

#[tauri::command]
async fn scan(id: String) -> Result<Value, String> {
    let id = id.trim().to_string();
    let found = tauri::async_runtime::spawn_blocking(move || {
        discover::listen(Some(&id), std::time::Duration::from_secs(8))
            .into_iter()
            .find(|f| f.id == id)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match found {
        Some(f) => json!({"ok": true, "ip": f.ip, "version": f.version}),
        None => json!({"ok": false}),
    })
}

// ======================================================================
fn main() {
    let start_hidden = std::env::args().any(|a| a == "--hidden");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| open_main(app)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .setup(move |app| {
            log::init();
            let handle = app.handle().clone();
            let cfg = Arc::new(Mutex::new(config::load()));
            let emitter = handle.clone();
            let ctl = Controller::start(
                cfg.clone(),
                Box::new(move |s: &Snapshot| {
                    let _ = emitter.emit("state", s);
                    sync_tray(&emitter, s);
                }),
            );
            app.manage(AppState { ctl, cfg: cfg.clone(), tray_look: Mutex::new((false, None, String::new())) });

            let menu = build_menu(&handle, &cfg.lock().unwrap(), false)?;
            TrayIconBuilder::with_id("main")
                .icon(icons::tray(None))
                .tooltip("Luma")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        position,
                        ..
                    } = event
                    {
                        toggle_flyout(tray.app_handle(), position);
                    }
                })
                .build(app)?;
            // o primeiro estado pode ter chegado antes de a bandeja existir
            sync_tray(&handle, &app.state::<AppState>().ctl.snapshot());

            // flyout pronto de antemão: abre instantâneo
            let _ = build_flyout(&handle);
            if !start_hidden {
                open_main(&handle);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ui_ready, get_all, power, toggle, colour, white, brightness, scene, apply_preset,
            add_preset, rename_preset, update_preset_light, delete_preset, reorder_presets, reset_presets,
            close_main, minimize_main, set_pin, open_main_window, hide_flyout, quit, set_autostart, set_language,
            schedule_on, schedule_save, schedule_delete, save_manual, login, logout, pick_device, scan
        ])
        .build(tauri::generate_context!())
        .expect("failed to start Luma")
        .run(|_app, event| {
            // fechar janelas não encerra o app: ele fica na bandeja
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}
