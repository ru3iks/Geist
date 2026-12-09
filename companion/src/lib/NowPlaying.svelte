<script>
  import { api, on, fmtTime } from "./api.js";

  let np = $state({ available: false });
  let receivedAt = performance.now();
  let now = $state(performance.now());

  $effect(() => {
    api.getNowPlaying().then(set);
    const off = on("now-playing", set);
    let raf;
    const tick = () => { now = performance.now(); raf = requestAnimationFrame(tick); };
    raf = requestAnimationFrame(tick);
    return () => { off(); cancelAnimationFrame(raf); };
  });

  function set(v) { np = v; receivedAt = performance.now(); }

  // The backend updates twice a second; interpolate in between so the
  // progress bar moves smoothly.
  const position = $derived.by(() => {
    if (!np.available) return 0;
    const extra = np.state === "playing" ? now - receivedAt : 0;
    const p = np.position_ms + extra;
    return np.duration_ms ? Math.min(p, np.duration_ms) : p;
  });
  const pct = $derived(np.duration_ms ? (position / np.duration_ms) * 100 : 0);
  const source = $derived((np.source_app || "").replace(/\.exe$/i, "").split("!").pop());

  function seek(e) {
    if (!np.can_seek || !np.duration_ms) return;
    const r = e.currentTarget.getBoundingClientRect();
    const position_ms = Math.round(((e.clientX - r.left) / r.width) * np.duration_ms);
    api.media("seek", { position_ms });
  }
</script>

<section class="panel">
  <div class="panel-head"><h2>Now playing</h2><div class="spacer"></div>
    {#if source}<span class="muted small">{source}</span>{/if}
  </div>

  {#if np.available}
    <div class="art">
      {#if np.art}<img src={np.art} alt="" />{:else}<div class="noart">♪</div>{/if}
    </div>
    <div class="title" title={np.title}>{np.title || "Unknown title"}</div>
    <div class="artist">{np.artist}{np.album ? ` — ${np.album}` : ""}</div>

    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="bar" class:seekable={np.can_seek} onclick={seek}>
      <div class="fill" style="width:{pct}%"></div>
    </div>
    <div class="times muted"><span>{fmtTime(position)}</span><span>{fmtTime(np.duration_ms)}</span></div>

    <div class="controls">
      <button class="icon" aria-label="Previous" disabled={!np.can_previous} onclick={() => api.media("previous")}>
        <svg viewBox="0 0 24 24"><path d="M6 5h2v14H6zM20 5v14L9 12z" /></svg>
      </button>
      <button class="icon play" aria-label="Play or pause" disabled={!np.can_play_pause} onclick={() => api.media("play_pause")}>
        {#if np.state === "playing"}
          <svg viewBox="0 0 24 24"><path d="M7 5h4v14H7zM13 5h4v14h-4z" /></svg>
        {:else}
          <svg viewBox="0 0 24 24"><path d="M8 5v14l11-7z" /></svg>
        {/if}
      </button>
      <button class="icon" aria-label="Next" disabled={!np.can_next} onclick={() => api.media("next")}>
        <svg viewBox="0 0 24 24"><path d="M16 5h2v14h-2zM4 5v14l11-7z" /></svg>
      </button>
    </div>
  {:else}
    <div class="empty muted">Nothing is playing.<br />Start Spotify, a browser tab or any media app.</div>
  {/if}
</section>

<style>
  .small { font-size: 12px; }
  .art { aspect-ratio: 1; width: 100%; max-width: 210px; flex-shrink: 0; border-radius: 12px; overflow: hidden; background: var(--panel-2); align-self: center; }
  .art img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .noart { width: 100%; height: 100%; display: grid; place-items: center; font-size: 64px; color: #333a46;
    background: radial-gradient(circle at 30% 30%, #1f2530, #121419); }
  .title { margin-top: 14px; font-size: 18px; font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .artist { color: var(--muted); margin-top: 2px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .bar { margin-top: 14px; height: 6px; border-radius: 3px; background: var(--panel-2); overflow: hidden; }
  .bar.seekable { cursor: pointer; }
  .fill { height: 100%; background: var(--accent); border-radius: 3px; }
  .times { display: flex; justify-content: space-between; font-size: 12px; margin-top: 6px; font-variant-numeric: tabular-nums; }
  .controls { display: flex; justify-content: center; gap: 14px; margin-top: 8px; }
  .icon { width: 44px; height: 44px; padding: 0; border-radius: 50%; display: grid; place-items: center; }
  .icon svg { width: 20px; height: 20px; fill: currentColor; }
  .icon.play { width: 54px; height: 54px; background: var(--accent); color: #0b0c0f; border: none; }
  .icon.play:hover:not(:disabled) { background: #8ee6d4; }
  .empty { padding: 30px 0; text-align: center; line-height: 1.6; }
</style>
