/* A shared viewport boundary for renderer menus and popovers. */
(function(root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.OrbitOverlayGeometry = api;
})(globalThis, () => {
  const margin = 10;
  const gap = 7;
  const clamp = (value, low, high) => Math.max(low, Math.min(high, value));

  function point(viewport, size, x, y) {
    return {
      left: clamp(x, margin, viewport.width - size.width - margin),
      top: clamp(y, margin, viewport.height - size.height - margin)
    };
  }

  function beside(viewport, size, anchor) {
    const right = viewport.width - anchor.right - gap - margin;
    const left = anchor.left - gap - margin;
    const x = size.width > right && left > right ? anchor.left - size.width - gap : anchor.right + gap;
    return point(viewport, size, x, anchor.top);
  }

  function aboveOrBelow(viewport, size, anchor) {
    const below = Math.max(0, viewport.height - anchor.bottom - gap - margin);
    const above = Math.max(0, anchor.top - gap - margin);
    const flip = size.height > below && above > below;
    const room = flip ? above : below;
    const available = Math.max(0, viewport.height - 2 * margin);
    const height = Math.min(size.height, available, Math.max(room, Math.min(96, available)));
    const y = flip ? anchor.top - height - gap : anchor.bottom + gap;
    return {...point(viewport, {width: size.width, height}, anchor.left, y), height};
  }

  return {margin, point, beside, aboveOrBelow};
});
