// Modo demonstração: só roda quando a página é aberta num navegador comum
// (sem o Tauri). Serve para ver/testar a interface sem a lâmpada.
(() => {
  if (window.__TAURI__) return;
  const listeners = {};
  const query = new URLSearchParams(location.search);
  Lang.set(query.get('lang') || 'en'); // ?lang=pt
  const { tr } = Lang;
  const state = { on: true, mode: 'colour', h: 28, s: .85, v: .8, bright: .8, temp: .4, scene: null,
    transport: 'local', latency: 18, error: '', configured: true, kind: 'B' };
  let presets = [
    { id: 'laranja', name: tr('Orange'), kind: 'colour', h: 28, s: .85, v: 1, bright: 1, temp: .5 },
    { id: 'azul', name: tr('Blue'), kind: 'colour', h: 210, s: .9, v: 1, bright: 1, temp: .5 },
    { id: 'roxo', name: tr('Purple'), kind: 'colour', h: 275, s: .8, v: 1, bright: 1, temp: .5 },
    { id: 'rosa', name: tr('Pink'), kind: 'colour', h: 330, s: .75, v: 1, bright: 1, temp: .5 },
    { id: 'verde', name: tr('Green'), kind: 'colour', h: 140, s: .7, v: 1, bright: 1, temp: .5 },
    { id: 'quente', name: tr('Warm white'), kind: 'white', h: 0, s: 0, v: 1, bright: 1, temp: .12 },
    { id: 'frio', name: tr('Cool white'), kind: 'white', h: 0, s: 0, v: 1, bright: 1, temp: .9 },
    { id: 'noite', name: tr('Night'), kind: 'scene', scene: 'noite', bright: 1, temp: .5 },
    { id: 'por_do_sol', name: tr('Sunset'), kind: 'scene', scene: 'por_do_sol', bright: 1, temp: .5 },
  ];
  const emit = (ev, p) => (listeners[ev] || []).forEach(f => setTimeout(() => f(JSON.parse(JSON.stringify(p))), 30));
  const config = { device_id: 'demo0000000000000000', device_name: 'Desk lamp', language: query.get('lang') || '', locale: query.get('lang') || 'en', local_key: '', ip: '192.168.0.42',
    version: '3.5', mode: 'auto', email: '', logged_in: false, on_top: false, autostart: true };
  const schedule = { on: true, last: '', items: [
    { id: 'manha', minute: 420, preset: 'frio', light: presets.find(p => p.id === 'frio') },
    { id: 'noite', minute: 1140, preset: 'quente', light: presets.find(p => p.id === 'quente') },
  ] };
  const copy = x => JSON.parse(JSON.stringify(x));
  const handlers = {
    get_all: () => ({ state, config, presets, schedule: copy(schedule) }),
    schedule_on: a => { schedule.on = a.on; return copy(schedule); },
    schedule_save: a => {
      if (schedule.items.some(i => i.minute === a.minute && i.id !== a.id)) throw tr('There is already a color at this time.');
      const it = { id: a.id || 's' + Date.now(), minute: a.minute, preset: a.preset, light: presets.find(p => p.id === a.preset) || a.light };
      schedule.items = schedule.items.filter(i => i.id !== it.id).concat(it).sort((x, y) => x.minute - y.minute);
      return copy(schedule);
    },
    schedule_delete: a => { schedule.items = schedule.items.filter(i => i.id !== a.id); return copy(schedule); },
    power: a => { state.on = a.on; },
    toggle: () => { state.on = !state.on; },
    colour: a => Object.assign(state, { on: true, mode: 'colour', h: a.h, s: a.s, v: a.v ?? state.v }),
    white: a => Object.assign(state, { on: true, mode: 'white', bright: a.bright ?? state.bright, temp: a.temp ?? state.temp }),
    brightness: a => { state.on = true; if (state.mode === 'colour') state.v = a.x; else { state.mode = 'white'; state.bright = a.x; } },
    scene: a => Object.assign(state, { on: true, mode: 'scene', scene: a.id }),
    apply_preset: a => {
      const p = presets.find(x => x.id === a.id); if (!p) return;
      state.on = true;
      if (p.kind === 'white') Object.assign(state, { mode: 'white', bright: p.bright, temp: p.temp });
      else if (p.kind === 'scene') Object.assign(state, { mode: 'scene', scene: p.scene });
      else Object.assign(state, { mode: 'colour', h: p.h, s: p.s, v: p.v });
    },
    add_preset: a => { presets.push({ id: 'p' + Date.now(), name: a.name || tr('My light'), kind: state.mode, h: state.h, s: state.s, v: state.v, bright: state.bright, temp: state.temp, scene: state.scene }); return presets; },
    rename_preset: a => { const p = presets.find(x => x.id === a.id); if (p && a.name) p.name = a.name; return presets; },
    update_preset_light: a => presets,
    delete_preset: a => (presets = presets.filter(x => x.id !== a.id)),
    reorder_presets: a => (presets = a.ids.map(id => presets.find(x => x.id === id))),
    set_pin: a => a.on, set_autostart: a => a.on,
    set_language: a => Object.assign(config, { language: a.language, locale: a.language || 'en' }),
    login: () => new Promise(r => setTimeout(() => r([{ name: 'Desk lamp', id: 'demo0000000000000000', key: 'demo', online: true, category: 'dj' }]), 800)),
    logout: () => Object.assign(config, { logged_in: false }),
    pick_device: a => Object.assign(config, { device_id: a.dev.id, device_name: a.dev.name, logged_in: true }),
    scan: () => new Promise(r => setTimeout(() => r({ ok: true, ip: '192.168.0.42', version: '3.5' }), 900)),
    save_manual: a => Object.assign(config, a.data),
  };
  const touches = ['power', 'toggle', 'colour', 'white', 'brightness', 'scene', 'apply_preset'];
  window.Demo = {
    invoke: async (cmd, args) => {
      const r = handlers[cmd] ? await handlers[cmd](args || {}) : null;
      if (touches.includes(cmd)) emit('state', Object.assign({}, state, { latency: 12 + Math.round(Math.random() * 14) }));
      return r;
    },
    listen: (ev, fn) => { (listeners[ev] = listeners[ev] || []).push(fn); return Promise.resolve(() => {}); },
  };
})();
