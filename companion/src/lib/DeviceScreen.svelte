<script>
  // A 240x240 picture of what the Geist's ST7789 would show, drawn from
  // the frames the mock device actually received. Handy for designing the
  // firmware's screens before the hardware exists.
  import { on, fmtTime } from "./api.js";

  let { mode = "NowPlaying" } = $props();
  let canvas;
  let st = $state({});
  let bins = new Array(32).fill(0);
  let artImg = null;
  let artKey = null;

  $effect(() => {
    const a = on("mock-state", (s) => (st = s));
    const b = on("mock-spectrum", ([v]) => (bins = v));
    const ctx = canvas.getContext("2d");
    let raf;
    const loop = () => { draw(ctx); raf = requestAnimationFrame(loop); };
    raf = requestAnimationFrame(loop);
    return () => { a(); b(); cancelAnimationFrame(raf); };
  });

  function decodeArt(b64) {
    // RGB565 big-endian, 120x120 -> ImageData
    const raw = atob(b64);
    const img = new ImageData(120, 120);
    for (let i = 0, p = 0; i + 1 < raw.length; i += 2, p += 4) {
      const v = (raw.charCodeAt(i) << 8) | raw.charCodeAt(i + 1);
      img.data[p] = ((v >> 11) & 31) << 3;
      img.data[p + 1] = ((v >> 5) & 63) << 2;
      img.data[p + 2] = (v & 31) << 3;
      img.data[p + 3] = 255;
    }
    return img;
  }

  function fit(ctx, text, max) {
    if (ctx.measureText(text).width <= max) return text;
    while (text.length && ctx.measureText(text + "…").width > max) text = text.slice(0, -1);
    return text + "…";
  }

  function draw(ctx) {
    ctx.fillStyle = "#000";
    ctx.fillRect(0, 0, 240, 240);
    ctx.textBaseline = "top";
    const m = st.display_mode ?? mode;

    if (m === "Visualizer") {
      const bw = 240 / 32;
      for (let i = 0; i < 32; i++) {
        const h = (bins[i] / 255) * 200;
        ctx.fillStyle = `hsl(${170 - i * 2},60%,${45 + (bins[i] / 255) * 25}%)`;
        ctx.fillRect(i * bw + 1, 220 - h, bw - 2, h);
      }
      ctx.fillStyle = "#666";
      ctx.font = "10px sans-serif";
      ctx.fillText("32 bins from the app", 6, 226);
      return;
    }

    if (m === "Eq") {
      ctx.fillStyle = "#aaa";
      ctx.font = "12px sans-serif";
      ctx.fillText(`EQ ${st.eq_enabled ? "ON" : "BYPASS"}`, 10, 10);
      const bands = st.eq?.bands ?? [];
      const bw = 220 / Math.max(1, bands.length);
      bands.forEach((b, i) => {
        const h = (b.gain_db / 12) * 80;
        ctx.fillStyle = b.enabled ? "#78dcc8" : "#444";
        ctx.fillRect(10 + i * bw + 3, 130 - Math.max(h, 0), bw - 6, Math.abs(h) || 1);
      });
      ctx.fillStyle = "#333";
      ctx.fillRect(10, 130, 220, 1);
      return;
    }

    // Now playing
    if (st.art_rgb565) {
      if (artKey !== st.art_rgb565) {
        artKey = st.art_rgb565;
        artImg = decodeArt(st.art_rgb565);
      }
      ctx.putImageData(artImg, 60, 12);
    } else {
      ctx.fillStyle = "#111";
      ctx.fillRect(60, 12, 120, 120);
    }
    ctx.textAlign = "center";
    ctx.fillStyle = "#fff";
    ctx.font = "bold 15px sans-serif";
    ctx.fillText(fit(ctx, st.title || "—", 224), 120, 144);
    ctx.fillStyle = "#9aa";
    ctx.font = "12px sans-serif";
    ctx.fillText(fit(ctx, st.artist || "", 224), 120, 166);
    ctx.textAlign = "left";
    const pct = st.duration_ms ? Math.min(1, st.position_ms / st.duration_ms) : 0;
    ctx.fillStyle = "#222";
    ctx.fillRect(16, 196, 208, 4);
    ctx.fillStyle = "#78dcc8";
    ctx.fillRect(16, 196, 208 * pct, 4);
    ctx.fillStyle = "#777";
    ctx.font = "10px sans-serif";
    ctx.fillText(fmtTime(st.position_ms), 16, 206);
    ctx.textAlign = "right";
    ctx.fillText(fmtTime(st.duration_ms), 224, 206);
    ctx.textAlign = "center";
    ctx.fillText(st.playing ? "▶ playing" : "❚❚ paused", 120, 222);
    ctx.textAlign = "left";
  }
</script>

<canvas bind:this={canvas} width="240" height="240"></canvas>

<style>
  canvas { width: 240px; height: 240px; border-radius: 6px; border: 6px solid #202329; image-rendering: pixelated; display: block; margin: 0 auto; }
</style>
