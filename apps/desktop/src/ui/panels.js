/* Optional DOM adapter. It stores only sizes if the caller supplies a Storage object.
   Mount after the three splitters exist and call destroy() before unmounting. */
(function (scope) {
  'use strict';
  const selectors = {
    params: ['.sp-params', '--sp-param-width', 1],
    side: ['.sp-sideplots', '--sp-side-width', -1],
    density: ['.sp-density', '--sp-density-height', 1]
  };
  const clamp = (n, a, b) => Math.min(Math.max(a, b), Math.max(a, n));
  function mount(root, options = {}) {
    const key = options.key || 'sophy.panels.v1';
    const storage = options.storage;
    const listeners = [];
    const handles = Array.from(root.querySelectorAll('.sp-grip[data-split]'));
    let values = {}, drag = null, frame = 0;
    function on(el, type, listener) {
      el.addEventListener(type, listener);
      listeners.push(() => el.removeEventListener(type, listener));
    }
    function save() {
      try { if (storage) storage.setItem(key, JSON.stringify(values)); } catch (_) { /* session only */ }
    }
    try {
      const v = JSON.parse(storage && storage.getItem(key));
      if (v && typeof v === 'object') for (const p of Object.keys(selectors)) {
        if (Number.isFinite(v[p]) && v[p] > 0 && v[p] < 16384) values[p] = v[p];
      }
    } catch (_) { /* fresh layout */ }
    const panel = name => root.querySelector(selectors[name][0]);
    const size = name => name === 'density' ? panel(name).offsetHeight : panel(name).offsetWidth;
    function range(name){
      if (name === 'params') return [190, Math.floor(root.querySelector('.sp-analysis').clientWidth * .27)];
      if (name === 'side') return [288, Math.floor(root.querySelector('.sp-topplots').clientWidth * .45)];
      const short = window.matchMedia('(max-height:780px)').matches;
      return [short ? 200 : 211, panel('side').clientHeight - (short ? 175 : 189)];
    }
    function announce() {
      frame = 0;
      for (const h of handles) {
        if (!h.offsetWidth) continue;
        const p = h.dataset.split, [lo,hi] = range(p), value = size(p);
        h.setAttribute('aria-valuemin', String(lo));
        h.setAttribute('aria-valuemax', String(Math.max(lo,hi)));
        h.setAttribute('aria-valuenow', String(clamp(value,lo,hi)));
        h.setAttribute('aria-valuetext', value + ' px');
      }
    }
    function queue() { if(!frame) frame = requestAnimationFrame(announce); }
    function apply(p) {
      if (values[p] == null) root.style.removeProperty(selectors[p][1]);
      else root.style.setProperty(selectors[p][1], values[p] + 'px');
      queue();
    }
    function set(p,v) {
      if (v == null) delete values[p];
      else values[p] = Math.round(clamp(v,...range(p)));
      apply(p);
    }
    function reset() {
      values = {};
      for (const p of Object.keys(selectors)) apply(p);
      save();
    }
    function stop(cancel) {
      if (!drag) return;
      const d = drag; drag = null;
      if (cancel) { if (d.old == null) delete values[d.name]; else values[d.name] = d.old; apply(d.name); }
      if (d.handle.hasPointerCapture(d.id)) d.handle.releasePointerCapture(d.id);
      delete root.dataset.resizing; delete d.handle.dataset.moving; save();
    }
    const obs = new ResizeObserver(queue);
    for (const h of handles) {
      const name = h.dataset.split;
      if (!Object.prototype.hasOwnProperty.call(selectors,name) || !panel(name)) throw new Error('Invalid Sophy splitter: '+name);
      const sign = selectors[name][2], horizontal = name === 'density';
      const coord = e => horizontal ? e.clientY : e.clientX;
      apply(name); obs.observe(h); obs.observe(panel(name));
      on(h,'pointerdown',e=>{
        if (e.button !== 0 || drag || !e.isPrimary) return;
        h.setPointerCapture(e.pointerId); h.focus({preventScroll:true});
        drag = {handle:h,name,id:e.pointerId,at:coord(e),size:size(name),old:values[name]};
        root.dataset.resizing = name; h.dataset.moving = 'true'; e.preventDefault();
      });
      on(h,'pointermove',e=>{
        if (!drag || drag.handle !== h || drag.id !== e.pointerId) return;
        set(name,drag.size + sign * (coord(e) - drag.at));
      });
      for (const type of ['pointerup','pointercancel','lostpointercapture']) {
        on(h,type,e=>{ if (drag && drag.id===e.pointerId) stop(type==='pointercancel'); });
      }
      on(h,'dblclick',()=>{ set(name,null); save(); });
      on(h,'keydown',e=>{
        const negative = horizontal ? 'ArrowUp' : 'ArrowLeft';
        const positive = horizontal ? 'ArrowDown' : 'ArrowRight';
        if (e.key === 'Escape' && drag) { e.preventDefault(); stop(true); return; }
        if (![negative,positive,'Home','End','Enter'].includes(e.key)) return;
        e.preventDefault();
        const [lo,hi] = range(name);
        const delta = (e.shiftKey ? 32 : 8) * sign * (e.key===negative ? -1:1);
        set(name,e.key==='Enter' ? null : e.key==='Home' ? lo : e.key==='End' ? hi : size(name)+delta); save();
      });
    }
    on(window,'blur',()=>stop(true));
    queue();
    return {reset, destroy() { stop(true); obs.disconnect(); listeners.forEach(off=>off()); cancelAnimationFrame(frame); }};
  }
  scope.SophyPanels = Object.freeze({mount});
})(window);
