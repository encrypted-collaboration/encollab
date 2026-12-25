// CSP-safe UI dispatch: no inline handlers, no eval.
(function () {
  function resolveArg(arg, el, ev) {
    if (arg === '$value') return el.value;
    if (arg === '$checked') return el.checked;
    if (arg === '$files') return el.files;
    if (arg === '$el') return el;
    if (arg === '$event') return ev;
    return arg;
  }

  function invoke(el, attr, ev) {
    const raw = el.getAttribute(attr);
    if (!raw) return;
    let spec;
    try { spec = JSON.parse(raw); } catch (_) { return; }
    if (!Array.isArray(spec) || !spec.length) return;
    const fn = window[spec[0]];
    if (typeof fn !== 'function') return;
    const args = spec.slice(1).map((a) => resolveArg(a, el, ev));
    fn(...args);
  }

  function hydrate(root) {
    const scope = root && root.querySelectorAll ? root : document;
    const apply = (sel, fn) => scope.querySelectorAll(sel).forEach(fn);
    apply('[data-ui-bg]', (el) => { el.style.background = el.getAttribute('data-ui-bg') || ''; });
    apply('[data-ui-color]', (el) => { el.style.color = el.getAttribute('data-ui-color') || ''; });
    apply('[data-ui-ta]', (el) => { el.style.textAlign = el.getAttribute('data-ui-ta') || ''; });
    apply('[data-ui-w]', (el) => {
      const w = el.getAttribute('data-ui-w');
      if (w) { el.style.width = w; el.style.minWidth = w; }
    });
    apply('[data-ui-top]', (el) => { el.style.top = el.getAttribute('data-ui-top') || ''; });
    apply('[data-ui-box]', (el) => {
      const raw = el.getAttribute('data-ui-box');
      if (!raw) return;
      raw.split(';').forEach((part) => {
        const i = part.indexOf(':');
        if (i < 0) return;
        el.style[part.slice(0, i).trim()] = part.slice(i + 1).trim();
      });
    });
    apply('[data-ui-css]', (el) => {
      const raw = el.getAttribute('data-ui-css');
      if (raw) el.style.cssText = raw;
    });
  }

  window.hydrateUiStyles = hydrate;

  document.addEventListener('click', (ev) => {
    if (ev.target.closest('[data-ui-stop]')) ev.stopPropagation();
    const el = ev.target.closest('[data-ui-click]');
    if (el) invoke(el, 'data-ui-click', ev);
  });
  document.addEventListener('change', (ev) => {
    const el = ev.target.closest('[data-ui-change]');
    if (el) invoke(el, 'data-ui-change', ev);
  });
  document.addEventListener('input', (ev) => {
    const el = ev.target.closest('[data-ui-input]');
    if (el) invoke(el, 'data-ui-input', ev);
  });
  document.addEventListener('dragstart', (ev) => {
    const el = ev.target.closest('[data-ui-dragstart]');
    if (el) invoke(el, 'data-ui-dragstart', ev);
  });
  document.addEventListener('dragover', (ev) => {
    const el = ev.target.closest('[data-ui-dragover]');
    if (!el) return;
    ev.preventDefault();
    invoke(el, 'data-ui-dragover', ev);
  });
  document.addEventListener('drop', (ev) => {
    const el = ev.target.closest('[data-ui-drop]');
    if (!el) return;
    ev.preventDefault();
    invoke(el, 'data-ui-drop', ev);
  });
  document.addEventListener('dragend', (ev) => {
    const el = ev.target.closest('[data-ui-dragend]');
    if (el) invoke(el, 'data-ui-dragend', ev);
  });
  document.addEventListener('dragleave', (ev) => {
    const el = ev.target.closest('[data-ui-dragleave]');
    if (el) invoke(el, 'data-ui-dragleave', ev);
  });
  document.addEventListener('mousedown', (ev) => {
    const el = ev.target.closest('[data-ui-mousedown]');
    if (el) invoke(el, 'data-ui-mousedown', ev);
  });
  document.addEventListener('dblclick', (ev) => {
    const el = ev.target.closest('[data-ui-dblclick]');
    if (el) invoke(el, 'data-ui-dblclick', ev);
  });
  document.addEventListener('contextmenu', (ev) => {
    const el = ev.target.closest('[data-ui-contextmenu]');
    if (!el) return;
    ev.preventDefault();
    invoke(el, 'data-ui-contextmenu', ev);
  });

  const obs = new MutationObserver(() => hydrate(document));
  obs.observe(document.documentElement, { childList: true, subtree: true });
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', () => hydrate(document));
  } else {
    hydrate(document);
  }
})();
