// Interface language. English is the base: tr('Save') returns the text itself when
// there is no translation. The language comes from Rust (config.locale).
window.Lang = (() => {
  let cur = 'en', ready = false;
  // name of each language in itself, so anyone can find theirs
  const NAMES = { en: 'English', pt: 'Português', es: 'Español', fr: 'Français', de: 'Deutsch', it: 'Italiano',
    ja: '日本語', ko: '한국어', ru: 'Русский', zh: '中文' };
  const tr = (key, vars = {}) =>
    ((window.LOCALES[cur] || {})[key] || key).replace(/\{(\w+)\}/g, (m, k) => k in vars ? vars[k] : m);
  /** Translates the static texts: data-t (content) and data-ta="title placeholder" (attributes). */
  function apply() {
    document.documentElement.lang = cur === 'zh' ? 'zh-CN' : cur;
    document.querySelectorAll('[data-t]').forEach(el => {
      el.dataset.t = el.dataset.t || el.innerHTML.trim();
      el.innerHTML = tr(el.dataset.t); // only our own texts, never user data
    });
    document.querySelectorAll('[data-ta]').forEach(el => el.dataset.ta.split(' ').forEach(a => {
      const k = 't_' + a.replace('-', '_');
      el.dataset[k] = el.dataset[k] || el.getAttribute(a);
      el.setAttribute(a, tr(el.dataset[k]));
    }));
  }
  /** Returns true if the language changed. */
  function set(l) {
    l = l === 'en' || window.LOCALES[l] ? l : 'en';
    const changed = l !== cur;
    cur = l;
    // sem mudança, não mexe: apply() devolveria o texto inicial a quem já mudou (status etc.)
    if (changed || !ready) { ready = true; apply(); }
    return changed;
  }
  return { tr, set, NAMES };
})();
