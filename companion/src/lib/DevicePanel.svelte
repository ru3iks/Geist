<script>
  import { api, on } from "./api.js";
  import DeviceScreen from "./DeviceScreen.svelte";

  let { status } = $props();
  let ports = $state([]);
  let choice = $state("auto");
  let tab = $state("status");
  let log = $state([]);
  let displayMode = $state("NowPlaying");

  const stamp = (l) => ({ ...l, t: new Date(l.at).toLocaleTimeString() });

  $effect(() => {
    refreshPorts();
    api.getDeviceLog().then((lines) => (log = lines.map(stamp)));
    return on("device-log", (l) => {
      log.push(stamp(l));
      if (log.length > 300) log.splice(0, log.length - 300);
    });
  });

  // Keep the dropdown in sync with what the backend is doing.
  $effect(() => {
    const t = status.target;
    if (!t) return;
    choice = t.kind === "Port" ? `port:${t.port}` : t.kind.toLowerCase();
  });

  function refreshPorts() {
    api.listPorts().then((p) => (ports = p));
  }

  function pick(v) {
    choice = v;
    if (v === "none") api.disconnect();
    else if (v === "auto") api.connect({ kind: "Auto" });
    else if (v === "mock") api.connect({ kind: "Mock" });
    else api.connect({ kind: "Port", port: v.slice(5) });
  }

  function setMode(m) {
    displayMode = m;
    api.setDisplayMode(m);
  }

  const isMock = $derived(status.transport === "Mock device" && status.connection === "connected");
  const featureList = $derived(
    [
      status.features & 1 ? "on-device FFT" : null,
      status.features & 2 ? "EQ" : null,
      status.features & 4 ? "album art" : null,
    ].filter(Boolean).join(", ") || "—",
  );
</script>

<section class="panel">
  <div class="panel-head">
    <h2>Device</h2>
    <div class="spacer"></div>
    <select value={choice} onchange={(e) => pick(e.currentTarget.value)} onfocus={refreshPorts}>
      <option value="auto">Auto-detect Geist</option>
      <option value="mock">Mock device (no hardware)</option>
      {#each ports as p}
        <option value={`port:${p.name}`}>{p.name}{p.is_geist ? " · Geist" : ""} — {p.description}</option>
      {/each}
      <option value="none">Off</option>
    </select>
  </div>

  <div class="tabs">
    <button class:active={tab === "status"} onclick={() => (tab = "status")}>Status</button>
    <button class:active={tab === "screen"} onclick={() => (tab = "screen")}>Screen</button>
    <button class:active={tab === "log"} onclick={() => (tab = "log")}>Protocol log</button>
  </div>

  <div class="body">
    {#if tab === "status"}
      <dl>
        <dt>Link</dt><dd>{status.connection}{status.transport ? ` · ${status.transport}` : ""}</dd>
        <dt>Firmware</dt><dd>{status.firmware_version ?? "—"}</dd>
        <dt>Protocol</dt><dd>{status.protocol_version != null ? `v${status.protocol_version}` : "—"}</dd>
        <dt>Features</dt><dd>{featureList}</dd>
        <dt>Sample rate</dt><dd>{status.sample_rate ? `${status.sample_rate / 1000} kHz` : "—"}</dd>
        <dt>Output</dt><dd>{status.output ?? "—"}</dd>
        <dt>Volume</dt><dd>{status.volume ?? "—"}</dd>
        <dt>EQ on device</dt><dd>{status.eq_enabled == null ? "—" : status.eq_enabled ? "on" : "bypassed"}</dd>
      </dl>
      {#if status.last_error}<div class="err">{status.last_error}</div>{/if}
      {#if status.connection === "searching" && status.target?.kind === "Auto"}
        <p class="muted small">
          Plug in Geist, or pick <b>Mock device</b> above to try everything without hardware.
        </p>
      {/if}
    {:else if tab === "screen"}
      <div class="modes">
        {#each [["NowPlaying", "Now playing"], ["Visualizer", "Visualizer"], ["Eq", "EQ"]] as [m, n]}
          <button class:active={displayMode === m} onclick={() => setMode(m)}>{n}</button>
        {/each}
      </div>
      {#if isMock}
        <DeviceScreen mode={displayMode} />
        <p class="muted small">Drawn from the frames the mock device received, at the real 240×240 size.</p>
      {:else}
        <p class="muted small">
          The buttons above switch what the Geist display shows. Connect the
          <b>Mock device</b> to see a live preview of the screen here.
        </p>
      {/if}
    {:else}
      <div class="log mono">
        {#each log as l}
          <div class={l.dir}><span class="t">{l.t}</span> <span class="d">{l.dir}</span> {l.text}</div>
        {:else}
          <div class="muted">No traffic yet. Spectrum and ping frames are not logged.</div>
        {/each}
      </div>
    {/if}
  </div>
</section>

<style>
  select { max-width: 210px; }
  .tabs { display: flex; gap: 4px; margin-bottom: 10px; }
  .tabs button, .modes button { padding: 3px 10px; font-size: 12px; }
  .modes { display: flex; gap: 4px; justify-content: center; margin-bottom: 10px; }
  .body { flex: 1; min-height: 0; overflow: auto; }
  dl { display: grid; grid-template-columns: 110px 1fr; gap: 6px 10px; margin: 0; font-size: 13px; }
  dt { color: var(--muted); }
  dd { margin: 0; }
  .err { margin-top: 10px; color: var(--bad); font-size: 12px; }
  .small { font-size: 12px; line-height: 1.5; }
  .log { font-size: 11px; line-height: 1.5; word-break: break-all; }
  .log .t { color: #555c69; }
  .log .d { display: inline-block; width: 28px; color: var(--muted); }
  .log .tx .d { color: var(--accent); }
  .log .rx .d { color: var(--warn); }
</style>
