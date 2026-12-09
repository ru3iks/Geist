<script>
  import { api, fmtHz } from "./api.js";
  import { fitCanvas } from "./canvas.js";
  import { PRESETS } from "./presets.js";

  const KINDS = ["Peak", "LowShelf", "HighShelf", "LowPass", "HighPass"];
  const KIND_LABEL = { Peak: "Peak", LowShelf: "Low shelf", HighShelf: "High shelf", LowPass: "Low pass", HighPass: "High pass" };
  const F_MIN = 20, F_MAX = 20000, DB = 15;

  let eq = $state(null); // { settings, enabled }
  let curve = $state([]);
  let selected = $state(5);
  let canvas;
  let dragging = -1;

  // --- loading & sending -------------------------------------------------
  $effect(() => {
    api.getEq().then((s) => { eq = s; refreshCurve(); });
  });

  let pending = null, inflight = false;
  // Send at most ~25 times a second while dragging; always send the last value.
  function push() {
    pending = $state.snapshot(eq.settings);
    if (inflight) return;
    inflight = true;
    const settings = pending;
    pending = null;
    Promise.all([api.setEq(settings), api.eqCurve(settings)])
      .then(([, c]) => (curve = c))
      .finally(() => {
        setTimeout(() => {
          inflight = false;
          if (pending) push();
        }, 40);
      });
  }
  function refreshCurve() {
    api.eqCurve($state.snapshot(eq.settings)).then((c) => (curve = c));
  }

  function applyPreset(name) {
    eq.settings = PRESETS[name]();
    push();
  }
  function toggleEnabled() {
    api.setEqEnabled(!eq.enabled).then((s) => (eq.enabled = s.enabled));
  }

  // --- geometry ------------------------------------------------------------
  const L = Math.log10;
  const xOf = (f, W) => ((L(f) - L(F_MIN)) / (L(F_MAX) - L(F_MIN))) * W;
  const fOf = (x, W) => 10 ** (L(F_MIN) + (x / W) * (L(F_MAX) - L(F_MIN)));
  const yOf = (db, H) => H / 2 - (db / DB) * (H / 2) * 0.9;
  const dbOf = (y, H) => ((H / 2 - y) / ((H / 2) * 0.9)) * DB;
  const hasGain = (k) => k !== "LowPass" && k !== "HighPass";

  const maxBoost = $derived(curve.length ? Math.max(...curve.map((p) => p[1])) : 0);

  // --- drawing ---------------------------------------------------------------
  $effect(() => {
    const ctx = canvas.getContext("2d");
    const stop = fitCanvas(canvas, () => draw(ctx));
    return stop;
  });
  $effect(() => {
    // re-draw whenever these change
    curve; selected; eq?.enabled; eq && $state.snapshot(eq.settings);
    if (canvas) draw(canvas.getContext("2d"));
  });

  function draw(ctx) {
    const { width: W, height: H } = canvas;
    const dpr = window.devicePixelRatio || 1;
    ctx.clearRect(0, 0, W, H);
    ctx.font = `${11 * dpr}px "Segoe UI", system-ui, sans-serif`;
    ctx.fillStyle = "#5d6473";
    ctx.lineWidth = dpr;
    for (const f of [50, 100, 200, 500, 1000, 2000, 5000, 10000]) {
      const x = xOf(f, W);
      ctx.strokeStyle = "#1e222a";
      ctx.beginPath(); ctx.moveTo(x, 0); ctx.lineTo(x, H); ctx.stroke();
      ctx.fillText(fmtHz(f), x + 4 * dpr, H - 6 * dpr);
    }
    for (const db of [-12, -6, 0, 6, 12]) {
      const y = yOf(db, H);
      ctx.strokeStyle = db === 0 ? "#333946" : "#1e222a";
      ctx.beginPath(); ctx.moveTo(0, y); ctx.lineTo(W, y); ctx.stroke();
      ctx.fillText(`${db > 0 ? "+" : ""}${db}`, 4 * dpr, y - 4 * dpr);
    }
    if (!eq) return;

    const on = eq.enabled;
    if (curve.length) {
      ctx.beginPath();
      curve.forEach(([f, db], i) => {
        const x = xOf(f, W), y = yOf(Math.max(-DB, Math.min(DB, db)), H);
        i ? ctx.lineTo(x, y) : ctx.moveTo(x, y);
      });
      ctx.strokeStyle = on ? "#78dcc8" : "#4a505c";
      ctx.lineWidth = 2.5 * dpr;
      ctx.stroke();
      ctx.lineTo(W, yOf(0, H)); ctx.lineTo(0, yOf(0, H)); ctx.closePath();
      ctx.fillStyle = on ? "rgba(120,220,200,0.08)" : "rgba(80,80,90,0.06)";
      ctx.fill();
    }

    eq.settings.bands.forEach((b, i) => {
      const x = xOf(b.freq_hz, W);
      const y = yOf(hasGain(b.kind) ? b.gain_db : 0, H);
      const r = (i === selected ? 11 : 9) * dpr;
      ctx.beginPath();
      ctx.arc(x, y, r, 0, Math.PI * 2);
      ctx.fillStyle = !b.enabled ? "#2a2e37" : i === selected ? "#78dcc8" : "#1b3d37";
      ctx.fill();
      ctx.strokeStyle = b.enabled ? "#78dcc8" : "#4a505c";
      ctx.lineWidth = 1.5 * dpr;
      ctx.stroke();
      ctx.fillStyle = i === selected && b.enabled ? "#0b0c0f" : "#e8eaef";
      ctx.textAlign = "center"; ctx.textBaseline = "middle";
      ctx.fillText(String(i + 1), x, y + 0.5 * dpr);
      ctx.textAlign = "left"; ctx.textBaseline = "alphabetic";
    });
  }

  // --- interaction -------------------------------------------------------------
  function local(e) {
    const r = canvas.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    return [(e.clientX - r.left) * dpr, (e.clientY - r.top) * dpr];
  }
  function hit(e) {
    const [mx, my] = local(e);
    const { width: W, height: H } = canvas;
    const dpr = window.devicePixelRatio || 1;
    let best = -1, bestD = 16 * dpr;
    eq.settings.bands.forEach((b, i) => {
      const d = Math.hypot(xOf(b.freq_hz, W) - mx, yOf(hasGain(b.kind) ? b.gain_db : 0, H) - my);
      if (d < bestD) { best = i; bestD = d; }
    });
    return best;
  }
  function down(e) {
    if (!eq) return;
    const i = hit(e);
    if (i >= 0) {
      selected = i;
      dragging = i;
      canvas.setPointerCapture(e.pointerId);
    }
  }
  function move(e) {
    if (dragging < 0) {
      canvas.style.cursor = eq && hit(e) >= 0 ? "grab" : "default";
      return;
    }
    const [mx, my] = local(e);
    const { width: W, height: H } = canvas;
    const b = eq.settings.bands[dragging];
    b.freq_hz = Math.round(Math.min(F_MAX, Math.max(F_MIN, fOf(mx, W))));
    if (hasGain(b.kind)) b.gain_db = Math.round(Math.max(-12, Math.min(12, dbOf(my, H))) * 10) / 10;
    push();
  }
  function up() { dragging = -1; }
  function wheel(e) {
    if (!eq) return;
    e.preventDefault();
    const b = eq.settings.bands[selected];
    b.q = Math.round(Math.min(10, Math.max(0.1, b.q * (e.deltaY < 0 ? 1.1 : 1 / 1.1))) * 100) / 100;
    push();
  }
  function dbl(e) {
    const i = hit(e);
    if (i >= 0) { eq.settings.bands[i].gain_db = 0; push(); }
  }

  const band = $derived(eq?.settings.bands[selected]);
</script>

<section class="panel">
  <div class="panel-head">
    <h2>Equalizer</h2>
    {#if eq}
      <button class:active={eq.enabled} onclick={toggleEnabled}>{eq.enabled ? "On" : "Bypassed"}</button>
    {/if}
    <div class="spacer"></div>
    <select onchange={(e) => { applyPreset(e.currentTarget.value); e.currentTarget.value = ""; }}>
      <option value="">Presets…</option>
      {#each Object.keys(PRESETS) as p}<option value={p}>{p}</option>{/each}
    </select>
  </div>

  <div class="graph">
    <canvas
      bind:this={canvas}
      onpointerdown={down}
      onpointermove={move}
      onpointerup={up}
      onpointercancel={up}
      onwheel={wheel}
      ondblclick={dbl}
    ></canvas>
  </div>

  {#if eq}
    <div class="row chips">
      {#each eq.settings.bands as b, i}
        <button class="chip" class:active={i === selected} class:off={!b.enabled} onclick={() => (selected = i)}>
          <b>{i + 1}</b> {fmtHz(b.freq_hz)}
          <span class="muted">{hasGain(b.kind) ? `${b.gain_db > 0 ? "+" : ""}${b.gain_db.toFixed(1)}` : KIND_LABEL[b.kind]}</span>
        </button>
      {/each}
    </div>

    <div class="row editor">
      <span class="bandname">Band {selected + 1}</span>
      <label class="toggle"><input type="checkbox" bind:checked={band.enabled} onchange={push} /> On</label>
      <label>Type
        <select bind:value={band.kind} onchange={push}>
          {#each KINDS as k}<option value={k}>{KIND_LABEL[k]}</option>{/each}
        </select>
      </label>
      <label>Freq <input type="number" min="20" max="20000" step="1" bind:value={band.freq_hz} onchange={push} /> Hz</label>
      <label>Gain <input type="number" min="-12" max="12" step="0.5" bind:value={band.gain_db} onchange={push} disabled={!hasGain(band.kind)} /> dB</label>
      <label>Q <input type="number" min="0.1" max="10" step="0.05" bind:value={band.q} onchange={push} /></label>
      <div class="spacer"></div>
      <label>Preamp
        <input type="range" min="-24" max="6" step="0.5" bind:value={eq.settings.preamp_db} oninput={push} />
        <span class="mono pre">{eq.settings.preamp_db.toFixed(1)} dB</span>
      </label>
    </div>

    <div class="hint muted">
      Drag a point to set frequency and gain · scroll to change Q · double-click to reset gain.
      {#if eq.enabled && maxBoost > 0.5}
        <span class="warn">
          Peaks at +{maxBoost.toFixed(1)} dB, which can clip.
          <button class="link" onclick={() => { eq.settings.preamp_db = Math.max(-24, Math.round((eq.settings.preamp_db - maxBoost) * 2) / 2); push(); }}>Lower preamp</button>
        </span>
      {/if}
    </div>
  {/if}
</section>

<style>
  .graph { position: relative; flex: 1; min-height: 110px; background: #0f1115; border-radius: 10px; border: 1px solid var(--line); }
  canvas { position: absolute; inset: 0; width: 100%; height: 100%; touch-action: none; }
  .row { display: flex; align-items: center; gap: 12px; margin-top: 12px; flex-wrap: wrap; }
  .chips { gap: 6px; flex-wrap: nowrap; overflow-x: auto; }
  .chip { padding: 4px 9px; font-size: 12px; white-space: nowrap; }
  .chip.off { opacity: 0.5; }
  .chip b { color: var(--accent); margin-right: 2px; }
  .editor label { display: inline-flex; align-items: center; gap: 6px; color: var(--muted); font-size: 13px; }
  .bandname { font-weight: 600; }
  .pre { width: 62px; text-align: right; color: var(--text); }
  .hint { font-size: 12px; margin-top: 10px; }
  .warn { color: var(--warn); margin-left: 8px; }
  .link { background: none; border: none; color: var(--accent); padding: 0 4px; text-decoration: underline; }
</style>
