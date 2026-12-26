(() => {
  const $ = s => document.querySelector(s);
  const $$ = s => [...document.querySelectorAll(s)];
  const clamp = (x, a = 0, b = 1) => Math.max(a, Math.min(b, x));
  const T = window.__TAURI__;
  const { tr } = window.Lang;

  /* ================= estado ================= */
  const S = { on: false, mode: 'white', h: 30, s: 1, v: 1, bright: 1, temp: .5, scene: null,
              transport: null, latency: null, error: '', configured: false, kind: 'B' };
  let CFG = {};
  let PRESETS = [];
  let SCHED = { on: false, items: [] };
  let lastEdit = 0;
  let editing = false;

  /* ================= ponte com o Rust ================= */
  const call = (cmd, args = {}) => T ? T.core.invoke(cmd, args) : Demo.invoke(cmd, args);
  const on = (ev, fn) => T ? T.event.listen(ev, e => fn(e.payload)) : Demo.listen(ev, fn);

  /* ================= cores ================= */
  function hsv2rgb(h, s, v) {
    h = ((h % 360) + 360) % 360 / 60;
    const c = v * s, x = c * (1 - Math.abs(h % 2 - 1)), m = v - c;
    const [r, g, b] = h < 1 ? [c, x, 0] : h < 2 ? [x, c, 0] : h < 3 ? [0, c, x] : h < 4 ? [0, x, c] : h < 5 ? [x, 0, c] : [c, 0, x];
    return [Math.round((r + m) * 255), Math.round((g + m) * 255), Math.round((b + m) * 255)];
  }
  const rgbStr = a => `rgb(${a.join(',')})`;
  function whiteRGB(t) {
    const w = [255, 163, 81], n = [255, 244, 230], c = [188, 214, 255];
    const [a, b, k] = t < .5 ? [w, n, t * 2] : [n, c, (t - .5) * 2];
    return a.map((x, i) => Math.round(x + (b[i] - x) * k));
  }
  const kelvin = t => Math.round((2700 + t * 3800) / 50) * 50;

  const SCENES = [
    ['noite', 'Night', 'linear-gradient(120deg,#2a1608,#7a3d10,#3a1d07,#a5521a)', 14, [180, 90, 30]],
    ['leitura', 'Reading', 'linear-gradient(120deg,#e8c48f,#fff1d6,#d9a868,#fff7e8)', 12, [255, 225, 180]],
    ['foco', 'Focus', 'linear-gradient(120deg,#cfe1ff,#ffffff,#a9c8ff,#eef4ff)', 12, [220, 232, 255]],
    ['relax', 'Relax', 'linear-gradient(120deg,#8a5a2b,#d29a5a,#6b3f1a,#e3b47a)', 12, [220, 150, 90]],
    ['vela', 'Candle', 'linear-gradient(120deg,#ff7a00,#ffb347,#c84b00,#ffcf70)', 3, [255, 140, 40]],
    ['por_do_sol', 'Sunset', 'linear-gradient(120deg,#ff5f2e,#ff9a3c,#ff3f81,#8e2de2)', 7, [255, 110, 80]],
    ['oceano', 'Ocean', 'linear-gradient(120deg,#00c6ff,#0072ff,#0b3dbb,#00e0c7)', 8, [40, 140, 255]],
    ['aurora', 'Aurora', 'linear-gradient(120deg,#00ff87,#00c9a7,#7f00ff,#3f5efb)', 8, [60, 220, 170]],
    ['arco_iris', 'Rainbow', 'linear-gradient(90deg,#ff3b30,#ffcc00,#34c759,#00c7be,#007aff,#af52de,#ff2d55)', 6, [200, 120, 255]],
    ['festa', 'Party', 'linear-gradient(90deg,#ff2d55,#5856d6,#00c7be,#ffcc00,#ff2d55)', 2, [255, 60, 140]],
  ];
  const sceneOf = id => SCENES.find(s => s[0] === id) || SCENES[0];

  function currentRGB() {
    if (S.mode === 'colour') return hsv2rgb(S.h, S.s, 1);
    if (S.mode === 'scene') return sceneOf(S.scene)[4];
    return whiteRGB(S.temp);
  }
  function presetBg(p) {
    if (p.kind === 'white') return rgbStr(whiteRGB(p.temp));
    if (p.kind === 'scene') return sceneOf(p.scene)[2];
    return rgbStr(hsv2rgb(p.h, p.s, 1));
  }
  function presetMatches(p) {
    if (!S.on) return false;
    if (p.kind === 'colour') return S.mode === 'colour' && Math.abs(S.h - p.h) < 2 && Math.abs(S.s - p.s) < .03;
    if (p.kind === 'white') return S.mode === 'white' && Math.abs(S.temp - p.temp) < .03 && Math.abs(S.bright - p.bright) < .03;
    return S.mode === 'scene' && S.scene === p.scene;
  }

  /* ================= render ================= */
  // no máximo um desenho por quadro, mesmo que cheguem vários eventos
  let frame = 0;
  function render() { if (!frame) frame = requestAnimationFrame(renderNow); }
  function renderNow() {
    cancelAnimationFrame(frame); frame = 0;
    document.body.classList.toggle('off', !S.on);
    $('#sw').classList.toggle('on', S.on);
    const rgb = currentRGB();
    const lvl = S.mode === 'colour' ? S.v : S.bright;
    document.documentElement.style.setProperty('--glow', rgb.join(','));
    document.documentElement.style.setProperty('--glow-o', S.on ? (.22 + lvl * .38).toFixed(3) : 0);
    renderStatus(); renderBright(); renderWheelKnob(); renderWhite(); renderScenes(); markPresets();
  }

  const escapeHtml = s => String(s).replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]));
  function renderStatus() {
    const dot = $('#dot'), txt = $('#statusTxt');
    dot.className = 'dot';
    if (!S.configured) { dot.classList.add('err'); txt.textContent = tr('Click the gear to set up'); }
    else if (S.transport === 'local') { dot.classList.add('local'); txt.textContent = `${tr('Local network')}${S.latency != null ? ' · ' + S.latency + ' ms' : ''}`; }
    else if (S.transport === 'cloud') { dot.classList.add('cloud'); txt.textContent = tr('Cloud'); }
    else if (S.error && S.error !== tr('Looking for the bulb on your network…')) { dot.classList.add('err'); txt.textContent = tr('Disconnected'); }
    else { dot.classList.add('wait'); txt.textContent = S.error || tr('Connecting…'); }
    $('#diag').innerHTML = S.error ? `<b>${tr('Diagnostics:')}</b> ${escapeHtml(S.error)}` :
      (S.transport ? `${tr(S.transport === 'local' ? 'Local network' : 'Cloud')} · ${tr('type {kind}', { kind: S.kind })}` : '');
  }

  /* ================= envio (com ritmo) ================= */
  const sendQ = {};
  let sendTimer = null;
  function send(cmd, args) {
    lastEdit = performance.now();
    sendQ[cmd] = args || {};
    if (!sendTimer) sendTimer = setTimeout(flush, 0);
  }
  function flush() {
    sendTimer = null;
    const keys = Object.keys(sendQ);
    if (!keys.length) return;
    for (const k of keys) { const a = sendQ[k]; delete sendQ[k]; call(k, a).catch(() => {}); }
    sendTimer = setTimeout(() => { sendTimer = null; if (Object.keys(sendQ).length) flush(); }, 40);
  }

  /* ================= liga/desliga ================= */
  function togglePower() { S.on = !S.on; render(); send('power', { on: S.on }); }
  $('#sw').onclick = togglePower;
  $('#orb').onclick = togglePower;

  /* ================= segmented ================= */
  function setupSeg(el, onPick) {
    const btns = [...el.querySelectorAll('button')];
    const pill = el.querySelector('.pill');
    const place = i => {
      const w = (el.clientWidth - 4) / btns.length;
      pill.style.width = w + 'px';
      pill.style.transform = `translateX(${i * w}px)`;
      btns.forEach((b, j) => b.classList.toggle('active', j === i));
    };
    btns.forEach((b, i) => b.onclick = () => { place(i); onPick(i, b); });
    window.addEventListener('resize', () => place(Math.max(0, btns.findIndex(b => b.classList.contains('active')))));
    requestAnimationFrame(() => place(Math.max(0, btns.findIndex(b => b.classList.contains('active')))));
    return place;
  }
  let tab = 0;
  const placeTab = setupSeg($('#tabs'), i => goTab(i, true));
  function goTab(i, user) {
    tab = i;
    $('#track').style.transform = `translateX(${-i * 20}%)`;
    $$('.panel').forEach(p => p.classList.toggle('dim', +p.dataset.p !== i));
    if (!user) placeTab(i);
    if (i !== 3 && editing) setEditing(false);
    if (i === 4) renderSchedule();
    $('#bright').style.display = '';
  }

  /* ================= roda de cor ================= */
  const wheel = $('#wheel'), cv = $('#wheelCv'), knob = $('#knob');
  let knobPos = { x: 0, y: 0 }, knobTarget = { x: 0, y: 0 }, wheelDrag = false, knobAnim = null, drawn = false;

  function drawWheel() {
    const size = wheel.clientWidth, dpr = window.devicePixelRatio || 1, n = Math.round(size * dpr);
    if (!n) return;
    if (cv.width === n && drawn) return renderWheelKnob(true);
    drawn = true;
    cv.width = cv.height = n;
    const ctx = cv.getContext('2d'), img = ctx.createImageData(n, n), r = n / 2;
    for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) {
      const dx = x - r + .5, dy = r - y - .5, d = Math.hypot(dx, dy) / r;
      if (d > 1.005) continue;
      const h = (Math.atan2(dy, dx) * 180 / Math.PI + 360) % 360;
      const [R, G, B] = hsv2rgb(h, Math.pow(clamp(d), .9), 1), i = (y * n + x) * 4;
      img.data[i] = R; img.data[i + 1] = G; img.data[i + 2] = B;
      img.data[i + 3] = d > 1 ? Math.round(255 * (1.005 - d) / .005) : 255;
    }
    ctx.putImageData(img, 0, 0);
    renderWheelKnob(true);
  }
  function hsToXY(h, s) {
    const r = wheel.clientWidth / 2, a = h * Math.PI / 180, d = Math.pow(clamp(s), 1 / .9) * r;
    return { x: r + Math.cos(a) * d, y: r - Math.sin(a) * d };
  }
  function renderWheelKnob(snap) {
    knobTarget = hsToXY(S.h, S.s);
    knob.style.background = rgbStr(hsv2rgb(S.h, S.s, 1));
    if (snap || wheelDrag) { knobPos = { ...knobTarget }; placeKnob(); return; }
    if (!knobAnim) knobAnim = requestAnimationFrame(animKnob);
  }
  function animKnob() {
    knobPos.x += (knobTarget.x - knobPos.x) * .18;
    knobPos.y += (knobTarget.y - knobPos.y) * .18;
    placeKnob();
    if (Math.hypot(knobTarget.x - knobPos.x, knobTarget.y - knobPos.y) > .3) knobAnim = requestAnimationFrame(animKnob);
    else { knobPos = { ...knobTarget }; placeKnob(); knobAnim = null; }
  }
  const placeKnob = () => knob.style.transform = `translate(${knobPos.x}px,${knobPos.y}px)`;
  function pickWheel(e) {
    const rc = wheel.getBoundingClientRect(), r = rc.width / 2;
    const dx = e.clientX - rc.left - r, dy = r - (e.clientY - rc.top);
    let s = clamp(Math.hypot(dx, dy) / r);
    s = s < .04 ? 0 : Math.pow(s, .9);
    S.h = (Math.atan2(dy, dx) * 180 / Math.PI + 360) % 360;
    S.s = s; S.mode = 'colour'; S.on = true;
    render();
    send('colour', { h: Math.round(S.h), s: +S.s.toFixed(3), v: +S.v.toFixed(3) });
  }
  wheel.addEventListener('pointerdown', e => { wheelDrag = true; wheel.classList.add('dragging'); wheel.setPointerCapture(e.pointerId); pickWheel(e); });
  wheel.addEventListener('pointermove', e => { if (wheelDrag) pickWheel(e); });
  const endWheel = () => { if (!wheelDrag) return; wheelDrag = false; wheel.classList.remove('dragging'); };
  wheel.addEventListener('pointerup', endWheel);
  wheel.addEventListener('pointercancel', endWheel);

  /* ================= branco ================= */
  const WHITES = [['Candle', 0], ['Warm', .2], ['Neutral', .5], ['Cool', .78], ['Daylight', 1]];
  $('#wChips').innerHTML = WHITES.map(([n, t], i) =>
    `<button class="chip" data-i="${i}"><i style="background:${rgbStr(whiteRGB(t))}"></i><span data-t>${n}</span></button>`).join('');
  $$('#wChips .chip').forEach(c => c.onclick = () => {
    S.temp = WHITES[+c.dataset.i][1]; S.mode = 'white'; S.on = true; render();
    send('white', { bright: +S.bright.toFixed(3), temp: S.temp });
  });
  function renderWhite() {
    $('#wOrb').style.setProperty('--wcol', rgbStr(whiteRGB(S.temp)));
    $('#kelvin').innerHTML = `${kelvin(S.temp)}<small>K</small>`;
    $('#tThumb').style.left = `calc(10px + (100% - 20px) * ${S.temp})`;
  }
  dragSlider($('#temp'), x => {
    S.temp = x; S.mode = 'white'; S.on = true; render();
    send('white', { bright: +S.bright.toFixed(3), temp: +x.toFixed(3) });
  }, 10, () => S.temp);

  /* ================= cenas ================= */
  $('#scenes').innerHTML = SCENES.map(([id, n, g, sp]) =>
    `<button class="scene" data-s="${id}" style="--g:${g};--sp:${sp}s"><span data-t>${n}</span></button>`).join('');
  $$('.scene').forEach(b => b.onclick = () => {
    S.scene = b.dataset.s; S.mode = 'scene'; S.on = true; render(); send('scene', { id: S.scene });
  });
  const renderScenes = () => $$('.scene').forEach(b => b.classList.toggle('sel', S.on && S.mode === 'scene' && S.scene === b.dataset.s));

  /* ================= brilho ================= */
  const brightEl = $('#bright');
  function renderBright() {
    const x = S.mode === 'colour' ? S.v : S.bright;
    brightEl.style.setProperty('--b', x.toFixed(3));
    $('#pct').textContent = Math.round(x * 100) + '%';
  }
  dragSlider(brightEl, x => {
    x = Math.max(.01, x);
    if (S.mode === 'colour') S.v = x; else { S.bright = x; S.mode = 'white'; }
    S.on = true; render(); send('brightness', { x: +x.toFixed(3) });
  }, 0, () => S.mode === 'colour' ? S.v : S.bright);

  function dragSlider(el, onVal, pad, cur) {
    let active = false;
    const val = e => { const r = el.getBoundingClientRect(); return clamp((e.clientX - r.left - pad) / (r.width - pad * 2)); };
    el.addEventListener('pointerdown', e => { active = true; el.classList.add('dragging'); el.setPointerCapture(e.pointerId); onVal(val(e)); });
    el.addEventListener('pointermove', e => { if (active) onVal(val(e)); });
    const end = () => { active = false; el.classList.remove('dragging'); };
    el.addEventListener('pointerup', end); el.addEventListener('pointercancel', end);
    el.addEventListener('wheel', e => { e.preventDefault(); onVal(clamp(cur() + (e.deltaY < 0 ? .05 : -.05))); }, { passive: false });
  }

  /* ================= predefinições ================= */
  const ICON_WHITE = '<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="4"/><path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6l1.4 1.4M17 17l1.4 1.4M5.6 18.4L7 17M17 7l1.4-1.4"/></svg>';
  const ICON_SCENE = '<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="rgba(255,255,255,.85)" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l1.8 4.7L18.5 9l-4.7 1.8L12 15.5l-1.8-4.7L5.5 9l4.7-1.3z"/></svg>';

  function renderPresets() {
    const box = $('#presets');
    box.innerHTML = '';
    PRESETS.forEach((p, i) => {
      const t = document.createElement('div');
      t.className = 'tile';
      t.dataset.id = p.id;
      t.draggable = editing;
      t.innerHTML = `<button class="del" title="${tr('Delete')}"><svg viewBox="0 0 12 12"><path d="M2.5 6h7" stroke="#fff" stroke-width="2" stroke-linecap="round"/></svg></button>
        <div class="sw" style="background:${presetBg(p)}">${p.kind === 'white' ? ICON_WHITE : p.kind === 'scene' ? ICON_SCENE : ''}</div>
        <div class="nm">${escapeHtml(p.name)}</div>`;
      t.querySelector('.del').onclick = ev => { ev.stopPropagation(); askDelete(p); };
      t.onclick = () => editing ? askRename(p) : applyPreset(p);
      // arrastar para reordenar (no modo Editar)
      t.addEventListener('dragstart', ev => { t.classList.add('dragging'); ev.dataTransfer.setData('text/plain', p.id); ev.dataTransfer.effectAllowed = 'move'; });
      t.addEventListener('dragend', () => t.classList.remove('dragging'));
      t.addEventListener('dragover', ev => { if (!editing) return; ev.preventDefault(); t.classList.add('over'); });
      t.addEventListener('dragleave', () => t.classList.remove('over'));
      t.addEventListener('drop', ev => {
        ev.preventDefault(); t.classList.remove('over');
        const from = ev.dataTransfer.getData('text/plain');
        if (!from || from === p.id) return;
        const ids = PRESETS.map(x => x.id).filter(x => x !== from);
        ids.splice(ids.indexOf(p.id), 0, from);
        PRESETS = ids.map(id => PRESETS.find(x => x.id === id));
        renderPresets();
        call('reorder_presets', { ids });
      });
      box.appendChild(t);
    });
    const add = document.createElement('div');
    add.className = 'tile add';
    add.innerHTML = `<div class="sw"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg></div><div class="nm">${tr('Save current')}</div>`;
    add.onclick = askNew;
    box.appendChild(add);
    markPresets();
  }
  function markPresets() {
    $$('#presets .tile[data-id]').forEach(t => {
      const p = PRESETS.find(x => x.id === t.dataset.id);
      const sel = p && presetMatches(p);
      t.classList.toggle('sel', !!sel);
      t.querySelector('.sw').classList.toggle('sel', !!sel);
    });
  }
  function applyPreset(p) {
    S.on = true;
    if (p.kind === 'white') Object.assign(S, { mode: 'white', bright: p.bright, temp: p.temp });
    else if (p.kind === 'scene') Object.assign(S, { mode: 'scene', scene: p.scene });
    else Object.assign(S, { mode: 'colour', h: p.h, s: p.s, v: p.v });
    render();
    send('apply_preset', { id: p.id });
  }
  function setEditing(v) {
    editing = v;
    $('#presets').classList.toggle('editing', v);
    $('#bEdit').textContent = tr(v ? 'Done' : 'Edit');
    $('#presetsHint').textContent = tr(v ? 'Click to rename · drag to reorder' : 'They also show up in the tray icon, near the clock.');
    renderPresets();
  }
  $('#bEdit').onclick = () => setEditing(!editing);

  function describeCurrent() {
    if (S.mode === 'colour') return tr('Saves the current color.');
    if (S.mode === 'scene') return tr('Saves the scene “{name}”.', { name: tr(sceneOf(S.scene)[1]) });
    return tr('Saves the current white ({k}K, {b}%).', { k: kelvin(S.temp), b: Math.round(S.bright * 100) });
  }
  function suggestName(l = S) {
    const kind = l.mode || l.kind;
    if (kind === 'scene') return tr(sceneOf(l.scene)[1]);
    if (kind === 'white') return tr(l.temp < .35 ? 'Warm white' : l.temp > .65 ? 'Cool white' : 'Neutral white');
    const names = [[15, 'Red'], [40, 'Orange'], [65, 'Yellow'], [160, 'Green'], [195, 'Cyan'], [250, 'Blue'], [290, 'Purple'], [335, 'Pink'], [361, 'Red']];
    if (l.s < .15) return tr('White');
    return tr(names.find(([lim]) => l.h < lim)[1]);
  }
  function askNew() {
    alertBox({
      title: tr('New preset'), msg: describeCurrent(), value: suggestName(),
      buttons: [[tr('Cancel')], [tr('Save'), 'bold', async name => { PRESETS = await call('add_preset', { name }); renderPresets(); toast(tr('Preset saved')); }]],
    });
  }
  function askRename(p) {
    alertBox({
      title: tr('Edit preset'), msg: tr('Change the name, or replace the light with the one that is on now.'), value: p.name,
      buttons: [
        [tr('Save name'), 'bold', async name => { PRESETS = await call('rename_preset', { id: p.id, name }); renderPresets(); }],
        [tr('Use current light'), '', async name => {
          if (name && name !== p.name) await call('rename_preset', { id: p.id, name });
          PRESETS = await call('update_preset_light', { id: p.id }); renderPresets(); toast(tr('Light updated'));
        }],
        [tr('Cancel')],
      ],
    });
  }
  function askDelete(p) {
    alertBox({
      title: tr('Delete “{name}”?', { name: p.name }), msg: tr('It will be removed from Luma and from the tray menu.'),
      buttons: [[tr('Cancel')], [tr('Delete'), 'red bold', async () => { PRESETS = await call('delete_preset', { id: p.id }); renderPresets(); }]],
    });
  }
  $$('[data-save]').forEach(b => b.onclick = askNew);

  /* ================= horários ================= */
  const hhmm = m => String(Math.floor(m / 60)).padStart(2, '0') + ':' + String(m % 60).padStart(2, '0');
  const swatch = p => `<span class="sw" style="background:${presetBg(p)}"></span>`;
  /** Horário que vale agora: o último que já começou hoje, ou o último de ontem. */
  function activeItem() {
    const d = new Date(), now = d.getHours() * 60 + d.getMinutes(), its = SCHED.items;
    return its.filter(i => i.minute <= now).pop() || its[its.length - 1];
  }
  let shownItem = null;
  function renderSchedule() {
    const box = $('#schedList'), cur = SCHED.on && activeItem();
    shownItem = cur;
    $('#swSched').classList.toggle('on', SCHED.on);
    $('#swSched').setAttribute('aria-pressed', SCHED.on);
    box.classList.toggle('off', !SCHED.on);
    box.innerHTML = '';
    SCHED.items.forEach(it => {
      const b = document.createElement('button');
      b.className = 's-row';
      b.innerHTML = `${swatch(it.light)}<span class="nm">${escapeHtml(it.light.name)}</span>${it === cur ? `<span class="now">${tr('now')}</span>` : ''}<span class="tm">${hhmm(it.minute)}</span>`;
      b.onclick = () => openSched(it);
      box.appendChild(b);
    });
    const add = document.createElement('button');
    add.className = 's-row new';
    add.textContent = '＋ ' + tr('New time');
    add.onclick = () => openSched(null);
    box.appendChild(add);
    $('#schedHint').textContent = tr(CFG.autostart
      ? 'Works while Luma is in the tray. If the bulb is off, the color changes when it turns on.'
      : "Luma needs to be running in the tray. Turn on “Start with Windows” in the settings so you don't forget.");
  }
  $('#swSched').onclick = async () => { SCHED = await call('schedule_on', { on: !SCHED.on }); renderSchedule(); };
  setInterval(() => { if (tab === 4 && SCHED.on && activeItem() !== shownItem) renderSchedule(); }, 15000);

  const lightOf = o => ({ kind: o.mode || o.kind, h: o.h, s: o.s, v: o.v, bright: o.bright, temp: o.temp, scene: o.scene });
  let schedItem = null, choices = [], chosen = 0;
  function openSched(it) {
    schedItem = it;
    $('#schedTitle').textContent = tr(it ? 'Edit time' : 'New time');
    $('#schedDel').style.display = it ? '' : 'none';
    $('#schedTime').value = it ? hhmm(it.minute) : '';
    const linked = it && PRESETS.some(p => p.id === it.preset);
    choices = PRESETS.map(p => ({ label: p.name, preset: p.id, light: p }));
    choices.unshift({ label: tr('Current light'), light: { ...lightOf(S), name: suggestName() } });
    // luz que não vem de uma predefinição: continua disponível ao editar
    if (it && !linked) choices.unshift({ label: it.light.name, light: it.light });
    choices.push({ label: tr('Another color'), custom: true, light: { kind: 'colour', h: 30, s: 1, v: 1, name: tr('Orange') } });
    chosen = linked ? choices.findIndex(c => c.preset === it.preset) : 0;
    renderPick();
    document.body.classList.add('sched-open');
  }
  function renderPick() {
    const box = $('#schedPick');
    box.innerHTML = '';
    choices.forEach((c, i) => {
      const t = document.createElement(c.custom ? 'label' : 'button');
      t.className = 'tile' + (i === chosen ? ' sel' : '');
      const bg = c.custom && i !== chosen ? 'conic-gradient(red,#ff0,#0f0,#0ff,#00f,#f0f,red)' : presetBg(c.light);
      t.innerHTML = `<span class="sw${i === chosen ? ' sel' : ''}" style="background:${bg}"></span><span class="nm">${escapeHtml(c.label)}</span>`;
      if (c.custom) {
        const inp = document.createElement('input');
        inp.type = 'color';
        inp.setAttribute('aria-label', tr('Another color'));
        inp.value = '#' + hsv2rgb(c.light.h, c.light.s, c.light.v).map(x => x.toString(16).padStart(2, '0')).join('');
        // abrir já seleciona: aceitar a cor que o seletor mostra não dispara "change"
        inp.onclick = () => {
          chosen = i;
          box.querySelectorAll('.tile').forEach(x => { x.classList.toggle('sel', x === t); x.querySelector('.sw').classList.toggle('sel', x === t); });
          t.querySelector('.sw').style.background = presetBg(c.light);
        };
        inp.onchange = () => {
          const l = hex2hsv(inp.value);
          c.light = { kind: 'colour', ...l, name: suggestName({ mode: 'colour', ...l }) };
          chosen = i; renderPick();
        };
        t.appendChild(inp);
      } else t.onclick = () => { chosen = i; renderPick(); };
      box.appendChild(t);
    });
  }
  function hex2hsv(hex) {
    const [r, g, b] = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255);
    const max = Math.max(r, g, b), d = max - Math.min(r, g, b);
    const h = !d ? 0 : max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
    return { h: Math.round(h * 60) % 360, s: +(max ? d / max : 0).toFixed(3), v: +Math.max(max, .01).toFixed(3) };
  }
  const closeSched = () => document.body.classList.remove('sched-open');
  $('#schedCancel').onclick = closeSched;
  $('#schedSave').onclick = async () => {
    const [h, m] = $('#schedTime').value.split(':').map(Number);
    if (!Number.isFinite(h) || !Number.isFinite(m)) { $('#schedTime').focus(); return toast(tr('Choose a time')); }
    const c = choices[chosen];
    try {
      SCHED = await call('schedule_save', { id: schedItem && schedItem.id, minute: h * 60 + m, light: { ...lightOf(c.light), name: c.light.name }, preset: c.preset || null });
    } catch (e) { return toast(String(e)); }
    renderSchedule(); closeSched();
    toast(tr(SCHED.on ? 'Time saved' : 'Saved. Turn on the switch to use it.'));
  };
  $('#schedDel').onclick = async () => { SCHED = await call('schedule_delete', { id: schedItem.id }); renderSchedule(); closeSched(); };

  /* ================= alerta ================= */
  let alertDone = null;
  function alertBox({ title, msg, value, buttons }) {
    $('#alertTitle').textContent = title;
    $('#alertMsg').textContent = msg || '';
    const inp = $('#alertInput');
    inp.style.display = value === undefined ? 'none' : '';
    inp.value = value || '';
    const box = $('#alertBtns');
    box.className = 'alert-btns' + (buttons.length === 2 ? ' two' : '');
    box.innerHTML = '';
    buttons.forEach(([label, cls, fn]) => {
      const b = document.createElement('button');
      b.textContent = label; if (cls) b.className = cls;
      b.onclick = () => { closeAlert(); if (fn) fn(inp.value.trim()); };
      box.appendChild(b);
    });
    alertDone = buttons.find(b => b[1] && b[1].includes('bold') && !b[1].includes('red'));
    document.body.classList.add('alert-open');
    if (value !== undefined) setTimeout(() => { inp.focus(); inp.select(); }, 60);
  }
  const closeAlert = () => document.body.classList.remove('alert-open');
  $('#alertBg').onclick = closeAlert;
  $('#alertInput').addEventListener('keydown', e => {
    if (e.key === 'Enter' && alertDone) { closeAlert(); alertDone[2]($('#alertInput').value.trim()); }
    if (e.key === 'Escape') closeAlert();
  });

  /* ================= toast ================= */
  let toastT;
  function toast(msg) {
    const t = $('#toast'); t.textContent = msg; t.classList.add('show');
    clearTimeout(toastT); toastT = setTimeout(() => t.classList.remove('show'), 1800);
  }

  /* ================= configurações ================= */
  const openSheet = () => { fillSheet(); document.body.classList.add('sheet-open'); };
  const closeSheet = () => document.body.classList.remove('sheet-open');
  $('#bSettings').onclick = openSheet;
  $('#bDone').onclick = closeSheet;
  $('#backdrop').onclick = () => { closeSheet(); closeSched(); };

  const placeS = setupSeg($('#sTabs'), i => { $('#paneAcc').classList.toggle('show', i === 0); $('#paneMan').classList.toggle('show', i === 1); });
  const VERS = ['auto', '3.3', '3.4', '3.5'], MODES = ['auto', 'local', 'cloud'];
  let vSel = 'auto', mSel = 'auto';
  const placeV = setupSeg($('#vTabs'), (i, b) => vSel = b.dataset.v);
  const placeM = setupSeg($('#mTabs'), (i, b) => mSel = b.dataset.v);

  function fillSheet() {
    $('#iId').value = CFG.device_id || '';
    $('#iKey').value = CFG.local_key || '';
    $('#iIp').value = CFG.ip || '';
    vSel = CFG.version || 'auto'; mSel = CFG.mode || 'auto';
    placeV(Math.max(0, VERS.indexOf(vSel))); placeM(Math.max(0, MODES.indexOf(mSel)));
    $('#iEmail').value = CFG.email || '';
    $('#loginBox').classList.toggle('show', !CFG.logged_in);
    $('#accBox').classList.toggle('show', !!CFG.logged_in);
    $('#accEmail').value = CFG.email || '';
    $('#swAuto').classList.toggle('on', !!CFG.autostart);
    requestAnimationFrame(() => placeS($('#paneMan').classList.contains('show') ? 1 : 0));
  }
  $('#bEye').onclick = () => { const k = $('#iKey'); k.type = k.type === 'password' ? 'text' : 'password'; };
  $('#swAuto').onclick = async () => {
    CFG.autostart = await call('set_autostart', { on: !CFG.autostart });
    $('#swAuto').classList.toggle('on', CFG.autostart);
    renderSchedule();
    toast(tr(CFG.autostart ? 'Opens with Windows' : 'No longer opens with Windows'));
  };
  $('#bQuit').onclick = () => call('quit');
  $('#iLang').onchange = async () => { useConfig(await call('set_language', { language: $('#iLang').value })); };
  function fillLangs() {
    $('#iLang').innerHTML = `<option value="">${tr('System language')}</option>` +
      Object.entries(Lang.NAMES).map(([k, n]) => `<option value="${k}">${n}</option>`).join('');
    $('#iLang').value = CFG.language || '';
  }
  /** Configuração nova: atualiza o nome da lâmpada e, se mudou, o idioma da tela toda. */
  function useConfig(c) {
    CFG = c;
    if (Lang.set(CFG.locale)) { fillLangs(); setEditing(editing); renderSchedule(); render(); if (devices) listDevices(devices); }
    $('#devName').textContent = CFG.device_name || tr('Bulb');
  }

  async function busy(btn, fn) {
    btn.classList.add('busy'); btn.disabled = true;
    try { return await fn(); } finally { btn.classList.remove('busy'); btn.disabled = false; }
  }
  $('#bLogin').onclick = async () => {
    const email = $('#iEmail').value.trim(), password = $('#iPass').value;
    if (!email || !password) return toast(tr('Fill in email and password'));
    let devs;
    try { devs = await busy($('#bLogin'), () => call('login', { email, password })); }
    catch (e) { return toast(String(e)); }
    $('#iPass').value = '';
    CFG.logged_in = true; CFG.email = email.toLowerCase();
    fillSheet(); listDevices(devs);
    toast(tr('Devices found: {n}', { n: devs.length }));
    const bulbs = devs.filter(d => /dj|light|lamp|l[aâ]mpada/i.test((d.category || '') + ' ' + d.name));
    const mine = devs.find(d => d.id === CFG.device_id) || (bulbs.length === 1 ? bulbs[0] : null);
    if (mine) pickDevice(mine);
  };
  $('#iPass').addEventListener('keydown', e => { if (e.key === 'Enter') $('#bLogin').click(); });
  $('#bRelogin').onclick = () => {
    $('#loginBox').classList.add('show'); $('#accBox').classList.remove('show');
    $('#iEmail').value = CFG.email || ''; $('#iPass').focus(); toast(tr('Type your password to refresh'));
  };
  $('#bLogout').onclick = async () => { CFG = await call('logout'); fillSheet(); toast(tr('Signed out')); };

  let devices = null;
  function listDevices(devs) {
    devices = devs;
    const box = $('#devList');
    if (!devs.length) { box.innerHTML = `<div class="row"><span class="caption" style="margin:0">${tr('No devices in this account.')}</span></div>`; return; }
    box.innerHTML = '';
    devs.forEach(d => {
      const row = document.createElement('div');
      row.className = 'row dev-row' + (d.id === CFG.device_id ? ' sel' : '');
      row.dataset.id = d.id;
      row.innerHTML = `<div class="meta"><div class="n">${escapeHtml(d.name)}</div><div class="s">${tr(d.online ? 'online' : 'offline')} · ${escapeHtml(d.id)}${d.key ? '' : ' · ' + tr('no key')}</div></div>
        <span class="chk"><svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg></span>`;
      row.onclick = () => pickDevice(d);
      box.appendChild(row);
    });
  }
  async function pickDevice(d) {
    CFG = await call('pick_device', { dev: d });
    $('#devName').textContent = CFG.device_name || tr('Bulb');
    $$('#devList .dev-row').forEach(r => r.classList.toggle('sel', r.dataset.id === d.id));
    toast(tr(d.key ? 'Local key found' : 'Bulb selected'));
  }
  $('#bScan').onclick = () => busy($('#bScan'), async () => {
    const id = $('#iId').value.trim();
    if (!id) { $('#iId').focus(); return toast(tr('Type the bulb ID first')); }
    toast(tr('Searching the network…'));
    const r = await call('scan', { id });
    if (r.ok) { $('#iIp').value = r.ip; if (r.version) { vSel = String(r.version); placeV(Math.max(0, VERS.indexOf(vSel))); } toast(tr('Found at {ip}', { ip: r.ip })); }
    else toast(tr('Not found yet. Save, and Luma will scan the network.'));
  });
  $('#bSave').onclick = async () => {
    CFG = await call('save_manual', { data: { device_id: $('#iId').value, local_key: $('#iKey').value, ip: $('#iIp').value, version: vSel, mode: mSel } });
    toast(tr('Saved. Reconnecting…')); closeSheet();
  };

  /* ================= janela ================= */
  $('#bPin').onclick = async () => {
    CFG.on_top = await call('set_pin', { on: !CFG.on_top });
    $('#bPin').classList.toggle('off', !CFG.on_top); toast(tr(CFG.on_top ? 'Always on top' : 'Normal window'));
  };

  /* ================= teclado ================= */
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape') closeSched();
    if (e.target.tagName === 'INPUT') return;
    if (e.key === 'Escape') { closeAlert(); closeSheet(); if (editing) setEditing(false); }
    if (['sheet-open', 'sched-open', 'alert-open'].some(c => document.body.classList.contains(c))) return;
    if (e.code === 'Space') { e.preventDefault(); togglePower(); }
    if (['1', '2', '3', '4', '5'].includes(e.key)) goTab(+e.key - 1);
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      const cur = S.mode === 'colour' ? S.v : S.bright, x = clamp(cur + (e.key === 'ArrowUp' ? .05 : -.05), .01);
      if (S.mode === 'colour') S.v = x; else S.bright = x;
      S.on = true; render(); send('brightness', { x: +x.toFixed(3) });
    }
  });

  /* ================= estado vindo do Rust ================= */
  let lateState = null;
  function onState(st) {
    const meta = ['transport', 'latency', 'error', 'configured', 'kind'];
    const wait = 1000 - (performance.now() - lastEdit), busyEditing = wait > 0 || wheelDrag;
    // o que foi ignorado durante a edição entra depois: o Rust não repete estado igual
    clearTimeout(lateState);
    if (busyEditing) lateState = setTimeout(() => onState(st), Math.max(wait, 100) + 20);
    for (const k in st) if (!busyEditing || meta.includes(k)) S[k] = st[k];
    render();
  }

  // animações contínuas só com a janela em uso (minimizada, o WebView não pausa sozinho)
  const setLive = () => document.body.classList.toggle('live', document.hasFocus());
  window.addEventListener('focus', () => { setLive(); if (tab === 4) renderSchedule(); });
  window.addEventListener('blur', setLive);
  setLive();

  async function boot() {
    const all = await call('get_all');
    CFG = all.config; PRESETS = all.presets; SCHED = all.schedule;
    Lang.set(CFG.locale); fillLangs();
    Object.assign(S, all.state);
    $('#devName').textContent = CFG.device_name || tr('Bulb');
    $('#bPin').classList.toggle('off', !CFG.on_top);
    let startTab = S.mode === 'colour' ? 0 : S.mode === 'scene' ? 2 : 1;
    try { if (localStorage.getItem('luma-tab') === '3') { startTab = 3; localStorage.removeItem('luma-tab'); } } catch (e) {}
    goTab(startTab);
    drawWheel(); renderPresets(); renderSchedule(); renderNow();
    on('state', onState);
    on('presets', p => { PRESETS = p; renderPresets(); });
    on('schedule', s => { SCHED = s; renderSchedule(); });
    on('goto-presets', () => { try { localStorage.removeItem('luma-tab'); } catch (e) {} goTab(3); });
    on('config', useConfig);
    call('ui_ready'); // direto: com a janela escondida, requestAnimationFrame pode não rodar
    if (!S.configured) setTimeout(openSheet, 500);
  }
  window.addEventListener('resize', () => { clearTimeout(window._rz); window._rz = setTimeout(drawWheel, 120); });
  boot();
})();
