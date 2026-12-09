<script>
  import NowPlaying from "./lib/NowPlaying.svelte";
  import Visualizer from "./lib/Visualizer.svelte";
  import EqEditor from "./lib/EqEditor.svelte";
  import DevicePanel from "./lib/DevicePanel.svelte";
  import { api, on } from "./lib/api.js";

  let status = $state({ connection: "disconnected" });

  $effect(() => {
    api.getDeviceStatus().then((s) => (status = s));
    return on("device-status", (s) => (status = s));
  });

  const label = $derived(
    {
      connected: `Connected · ${status.transport ?? ""}`,
      handshaking: `Talking to ${status.transport ?? "device"}…`,
      searching: "Looking for Geist…",
      disconnected: "Not connected",
    }[status.connection] ?? status.connection,
  );
</script>

<div class="shell">
  <header>
    <div class="brand">GEIST</div>
    <div class="spacer"></div>
    <div class="pill {status.connection}"><span class="dot"></span>{label}</div>
  </header>

  <main>
    <div class="left">
      <NowPlaying />
      <DevicePanel {status} />
    </div>
    <div class="right">
      <Visualizer />
      <EqEditor />
    </div>
  </main>
</div>

<style>
  .shell { height: 100%; display: flex; flex-direction: column; }
  header { display: flex; align-items: center; padding: 14px 20px 6px; }
  .brand { font-weight: 700; letter-spacing: 0.4em; font-size: 15px; }
  .pill {
    display: inline-flex; align-items: center; gap: 8px; padding: 5px 12px;
    border-radius: 999px; background: var(--panel); border: 1px solid var(--line);
    color: var(--muted); font-size: 13px;
  }
  .dot { width: 8px; height: 8px; border-radius: 50%; background: #555; }
  .pill.connected { color: var(--text); }
  .pill.connected .dot { background: var(--accent); box-shadow: 0 0 8px var(--accent); }
  .pill.handshaking .dot, .pill.searching .dot { background: var(--warn); animation: blink 1.2s infinite; }
  @keyframes blink { 50% { opacity: 0.3; } }
  main {
    flex: 1; min-height: 0; display: grid; grid-template-columns: 360px 1fr;
    gap: 14px; padding: 10px 20px 20px;
  }
  .left, .right { display: flex; flex-direction: column; gap: 14px; min-height: 0; }
  .left { overflow-y: auto; }
  .left > :global(*) { flex-shrink: 0; }
  .right > :global(:first-child) { flex: 1 1 0; min-height: 190px; }
  .right > :global(:last-child) { flex: 1.5 1 0; min-height: 0; }
  .left > :global(:last-child) { flex: 1 0 auto; min-height: 330px; }
</style>
