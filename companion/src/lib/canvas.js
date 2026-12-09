// Keeps a canvas's backing store matched to its CSS size and DPI.
export function fitCanvas(canvas, onResize) {
  const ro = new ResizeObserver(() => {
    const dpr = window.devicePixelRatio || 1;
    const r = canvas.getBoundingClientRect();
    canvas.width = Math.max(1, Math.round(r.width * dpr));
    canvas.height = Math.max(1, Math.round(r.height * dpr));
    onResize?.();
  });
  ro.observe(canvas);
  return () => ro.disconnect();
}
