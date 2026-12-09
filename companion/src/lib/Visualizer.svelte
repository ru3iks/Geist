<script>
  import { api, on } from "./api.js";
  import { fitCanvas } from "./canvas.js";

  const FLOOR = -72; // dBFS at the bottom of the display (same as the device)
  const MODES = [
    ["bars", "Bars"],
    ["line", "Curve"],
    ["wave", "Wave"],
    ["spectrogram", "Spectrogram"],
  ];

  let mode = $state(localStorage.getItem("viz-mode") ?? "bars");
  let previewEq = $state(false);
  let toDevice = $state(true);
  let info = $state({ source: "", sample_rate: 0, peak_db: -100, rms_db: -100, active: false });
  let canvas;
  let frame = null;
  let history = []; // for the spectrogram
  let peaks = [];

  $effect(() => { localStorage.setItem("viz-mode", mode); });
  $effect(() => { api.setVizOptions({ preview_eq: previewEq, stream_to_device: toDevice }); });

  $effect(() => {
    const ctx = canvas.getContext("2d");
    const stopFit = fitCanvas(canvas);
    const off = on("visualizer", (f) => {
      frame = f;
      info = f;
      history.push(f.bins);
      if (history.length > 400) history.shift();
    });
    let raf;
    const loop = () => { draw(ctx); raf = requestAnimationFrame(loop); };
    raf = requestAnimationFrame(loop);
    return () => { off(); stopFit(); cancelAnimationFrame(raf); };
  });

  const norm = (db) => Math.min(1, Math.max(0, (db - FLOOR) / -FLOOR));

  function color(t, a = 1) {
    // teal -> white as the level rises
    const r = Math.round(90 + 150 * t), g = Math.round(200 + 40 * t), b = Math.round(190 + 50 * t);
    return `rgba(${r},${g},${b},${a})`;
  }

  function draw(ctx) {
    const { width: W, height: H } = canvas;
    ctx.clearRect(0, 0, W, H);
    if (!frame) return;
    const bins = frame.bins;
    const n = bins.length;
    const dpr = window.devicePixelRatio || 1;

    if (mode === "bars") {
      const gap = 3 * dpr;
      const bw = (W - gap * (n - 1)) / n;
      if (peaks.length !== n) peaks = new Array(n).fill(0);
      for (let i = 0; i < n; i++) {
        const t = norm(bins[i]);
        const h = Math.max(2 * dpr, t * H);
        const x = i * (bw + gap);
        const g = ctx.createLinearGradient(0, H - h, 0, H);
        g.addColorStop(0, color(t));
        g.addColorStop(1, color(t, 0.25));
        ctx.fillStyle = g;
        ctx.beginPath();
        ctx.roundRect(x, H - h, bw, h, [3 * dpr, 3 * dpr, 0, 0]);
        ctx.fill();
        peaks[i] = Math.max(peaks[i] - 0.006, t);
        ctx.fillStyle = "rgba(232,234,239,0.7)";
        ctx.fillRect(x, H - peaks[i] * H - 2 * dpr, bw, 2 * dpr);
      }
    } else if (mode === "line") {
      ctx.beginPath();
      ctx.moveTo(0, H);
      for (let i = 0; i < n; i++) {
        const x = (i / (n - 1)) * W;
        ctx.lineTo(x, H - norm(bins[i]) * H);
      }
      ctx.lineTo(W, H);
      const g = ctx.createLinearGradient(0, 0, 0, H);
      g.addColorStop(0, "rgba(120,220,200,0.55)");
      g.addColorStop(1, "rgba(120,220,200,0.02)");
      ctx.fillStyle = g;
      ctx.fill();
      ctx.strokeStyle = "#78dcc8";
      ctx.lineWidth = 2 * dpr;
      ctx.beginPath();
      for (let i = 0; i < n; i++) {
        const x = (i / (n - 1)) * W, y = H - norm(bins[i]) * H;
        i ? ctx.lineTo(x, y) : ctx.moveTo(x, y);
      }
      ctx.stroke();
    } else if (mode === "wave") {
      const w = frame.wave;
      ctx.strokeStyle = "#262a33";
      ctx.lineWidth = dpr;
      ctx.beginPath(); ctx.moveTo(0, H / 2); ctx.lineTo(W, H / 2); ctx.stroke();
      ctx.strokeStyle = "#78dcc8";
      ctx.lineWidth = 2 * dpr;
      ctx.beginPath();
      for (let i = 0; i < w.length; i++) {
        const x = (i / (w.length - 1)) * W;
        const y = H / 2 - Math.max(-1, Math.min(1, w[i])) * (H / 2) * 0.95;
        i ? ctx.lineTo(x, y) : ctx.moveTo(x, y);
      }
      ctx.stroke();
    } else {
      const cols = history.length;
      const cw = W / 400;
      const rh = H / n;
      for (let c = 0; c < cols; c++) {
        const col = history[c];
        const x = W - (cols - c) * cw;
        for (let i = 0; i < n; i++) {
          const t = norm(col[i]);
          if (t < 0.02) continue;
          ctx.fillStyle = `rgba(120,220,200,${t * t})`;
          ctx.fillRect(x, H - (i + 1) * rh, cw + 0.5, rh + 0.5);
        }
      }
    }
  }

  const meter = (db) => `${Math.round(norm(db) * 100)}%`;
</script>

<section class="panel">
  <div class="panel-head">
    <h2>Visualizer</h2>
    <div class="modes">
      {#each MODES as [id, name]}
        <button class:active={mode === id} onclick={() => (mode = id)}>{name}</button>
      {/each}
    </div>
    <div class="spacer"></div>
    <label class="toggle" title="Run the audio through your EQ before analysing it, to preview roughly what Geist will output">
      <input type="checkbox" bind:checked={previewEq} /> Preview EQ
    </label>
    <label class="toggle" title="Stream these bars to the device's display (until the firmware does its own FFT)">
      <input type="checkbox" bind:checked={toDevice} /> Send to device
    </label>
  </div>

  <div class="stage">
    <canvas bind:this={canvas}></canvas>
    {#if !info.active}
      <div class="idle muted">Waiting for audio{info.source ? ` from ${info.source}` : ""}…</div>
    {/if}
  </div>

  <div class="foot muted">
    <span>{info.source || "No output device"}{info.sample_rate ? ` · ${info.sample_rate / 1000} kHz` : ""}</span>
    <div class="spacer"></div>
    <span class="lvl">Peak <span class="m"><i style="width:{meter(info.peak_db)}"></i></span></span>
    <span class="lvl">RMS <span class="m"><i style="width:{meter(info.rms_db)}"></i></span></span>
  </div>
</section>

<style>
  .modes { display: flex; gap: 4px; margin-left: 10px; }
  .modes button { padding: 3px 10px; font-size: 12px; }
  .stage { position: relative; flex: 1; min-height: 120px; }
  canvas { position: absolute; inset: 0; width: 100%; height: 100%; }
  .idle { position: absolute; inset: 0; display: grid; place-items: center; font-size: 13px; }
  .foot { display: flex; align-items: center; gap: 14px; font-size: 12px; margin-top: 10px; }
  .lvl { display: inline-flex; align-items: center; gap: 6px; }
  .m { width: 80px; height: 5px; background: var(--panel-2); border-radius: 3px; overflow: hidden; display: inline-block; }
  .m i { display: block; height: 100%; background: var(--accent); transition: width 60ms linear; }
</style>
