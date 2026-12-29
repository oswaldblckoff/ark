<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { DownloadProgressEvent, MotionTier } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { motionTier, onRefreshEngine }: Props = $props();

  let mountedMaps = $state<
    { map_id: string; min_zoom: number; max_zoom: number; tile_format: string }[]
  >([]);
  let downloadingStarter = $state(false);
  let dlProgress = $state<DownloadProgressEvent | null>(null);

  let lat = $state(43.7696);
  let lon = $state(11.2558);
  let zoom = $state(1);
  let radiusKm = $state(180);
  let nearby = $state<
    {
      pin: { package_id: string; entry_path: string; title: string; lat: number; lon: number };
      distance_km: number;
    }[]
  >([]);

  let showPinForm = $state(false);
  let pinTitle = $state("");
  let pinPkgId = $state("ark:pkg:user.vault");
  let pinEntry = $state("notes/welcome/ark-handbook.md");

  let mapId = $state("local.osm");
  let mapPath = $state("");
  let statusMsg = $state<string | null>(null);

  let stageEl = $state<HTMLElement | null>(null);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let viewW = $state(760);
  let viewH = $state(480);
  let isPanning = $state(false);

  const PRESETS = [
    { label: "Florence", lat: 43.7696, lon: 11.2558, radius: 40 },
    { label: "Baku", lat: 40.4093, lon: 49.8671, radius: 120 },
    { label: "World", lat: 20, lon: 10, radius: 9500 },
  ];

  async function refreshMapsAndPins() {
    try {
      mountedMaps = await invoke("list_mounted_maps");
      nearby = await invoke("query_map_nearby", {
        lat: Number(lat),
        lon: Number(lon),
        radiusKm: Number(radiusKm),
        limit: 50,
      });
    } catch (err) {
      statusMsg = String(err);
    }
  }

  async function downloadStarterMap() {
    downloadingStarter = true;
    statusMsg = "Downloading Protomaps Florence Vector Map (6.3 MB)…";
    try {
      await invoke("install_overlay_package", {
        packageId: "ark:pkg:maps.protomaps.firenze",
      });
      await onRefreshEngine();
      lat = 43.7696;
      lon = 11.2558;
      radiusKm = 40;
      await refreshMapsAndPins();
      statusMsg = "Florence offline vector map (.pmtiles v3) is ready!";
    } catch (err) {
      statusMsg = `Download failed: ${String(err)}`;
    } finally {
      downloadingStarter = false;
      dlProgress = null;
    }
  }

  async function mountLocalPmtiles() {
    if (!mapId.trim() || !mapPath.trim()) return;
    try {
      await invoke("mount_pmtiles_map", { mapId: mapId.trim(), path: mapPath.trim() });
      mapPath = "";
      await onRefreshEngine();
      await refreshMapsAndPins();
      statusMsg = "Mounted local .pmtiles archive.";
    } catch (err) {
      statusMsg = String(err);
    }
  }

  async function savePinHere() {
    if (!pinTitle.trim()) return;
    try {
      await invoke("pin_document_coordinates", {
        packageId: pinPkgId.trim() || "ark:pkg:user.vault",
        entryPath: pinEntry.trim() || "notes/welcome/ark-handbook.md",
        title: pinTitle.trim(),
        lat: Number(lat),
        lon: Number(lon),
        label: pinTitle.trim(),
      });
      pinTitle = "";
      showPinForm = false;
      await refreshMapsAndPins();
      statusMsg = `Pinned location at ${lat.toFixed(3)}, ${lon.toFixed(3)}.`;
    } catch (err) {
      statusMsg = String(err);
    }
  }

  function applyPreset(p: { lat: number; lon: number; radius: number }) {
    lat = p.lat;
    lon = p.lon;
    radiusKm = p.radius;
    zoom = 1;
    void refreshMapsAndPins();
  }

  function degreesPerPixel(): number {
    const baseSpanDeg = Math.max(0.08, (Number(radiusKm) / 111.0) * 2.4);
    return baseSpanDeg / (Math.min(viewW, viewH) * Math.max(zoom, 0.25));
  }

  function handlePointerDown(e: PointerEvent) {
    if (e.button !== 0 || !canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const dpp = degreesPerPixel();

    // Check pin click first
    for (const hit of nearby) {
      const px = viewW / 2 + (hit.pin.lon - lon) / dpp;
      const py = viewH / 2 - (hit.pin.lat - lat) / dpp;
      if (Math.hypot(px - sx, py - sy) <= 13) {
        workspaceStore.openDocument(
          hit.pin.package_id,
          hit.pin.entry_path,
          hit.pin.title,
          e.shiftKey ? "split" : "current",
        );
        return;
      }
    }

    isPanning = true;
    const startX = e.clientX;
    const startY = e.clientY;
    const origLat = lat;
    const origLon = lon;

    const onMove = (ev: PointerEvent) => {
      const dx = ev.clientX - startX;
      const dy = ev.clientY - startY;
      lon = Math.max(-180, Math.min(180, origLon - dx * dpp));
      lat = Math.max(-85, Math.min(85, origLat + dy * dpp));
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      isPanning = false;
      void refreshMapsAndPins();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  }

  function handleWheel(e: WheelEvent) {
    e.preventDefault();
    const next = zoom * (e.deltaY < 0 ? 1.18 : 0.84);
    zoom = Math.min(12, Math.max(0.25, Number(next.toFixed(2))));
  }

  function drawMapCanvas() {
    if (!canvasEl) return;
    const ctx = canvasEl.getContext("2d");
    if (!ctx) return;
    const dpr = Math.max(1, window.devicePixelRatio || 1);
    canvasEl.width = Math.round(viewW * dpr);
    canvasEl.height = Math.round(viewH * dpr);
    const pal = themeStore.activePalette;

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, viewW, viewH);

    // Coordinate graticule
    const dpp = degreesPerPixel();
    const rawStep = dpp * 85;
    const niceSteps = [0.01, 0.02, 0.05, 0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30];
    const degStep = niceSteps.find((s) => s >= rawStep) ?? 30;

    ctx.strokeStyle = pal.line;
    ctx.lineWidth = 1;
    ctx.fillStyle = pal.inkMuted;
    ctx.font = '10px ui-monospace, Consolas, monospace';

    const minLon = lon - (viewW / 2) * dpp;
    const maxLon = lon + (viewW / 2) * dpp;
    for (let gLon = Math.floor(minLon / degStep) * degStep; gLon <= maxLon; gLon += degStep) {
      const x = viewW / 2 + (gLon - lon) / dpp;
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x, viewH);
      ctx.stroke();
      ctx.fillText(`${gLon.toFixed(degStep < 1 ? 2 : 0)}°`, x + 4, 14);
    }

    const minLat = lat - (viewH / 2) * dpp;
    const maxLat = lat + (viewH / 2) * dpp;
    for (let gLat = Math.floor(minLat / degStep) * degStep; gLat <= maxLat; gLat += degStep) {
      const y = viewH / 2 - (gLat - lat) / dpp;
      ctx.beginPath();
      ctx.moveTo(0, y);
      ctx.lineTo(viewW, y);
      ctx.stroke();
      ctx.fillText(`${gLat.toFixed(degStep < 1 ? 2 : 0)}°`, 6, y - 4);
    }

    // Center search radius ring
    const ringRadiusPx = Math.min(viewW, viewH) * 0.41 * zoom;
    ctx.strokeStyle = pal.accent;
    ctx.globalAlpha = 0.28;
    ctx.setLineDash([5, 5]);
    ctx.beginPath();
    ctx.arc(viewW / 2, viewH / 2, Math.min(ringRadiusPx, Math.max(viewW, viewH)), 0, Math.PI * 2);
    ctx.stroke();
    ctx.setLineDash([]);
    ctx.globalAlpha = 1;

    // Center crosshair
    ctx.fillStyle = pal.accent;
    ctx.beginPath();
    ctx.arc(viewW / 2, viewH / 2, 4.5, 0, Math.PI * 2);
    ctx.fill();

    // Spatial knowledge pins
    for (const hit of nearby) {
      const px = viewW / 2 + (hit.pin.lon - lon) / dpp;
      const py = viewH / 2 - (hit.pin.lat - lat) / dpp;
      if (px < -40 || px > viewW + 40 || py < -40 || py > viewH + 40) continue;

      ctx.beginPath();
      ctx.arc(px, py, 12, 0, Math.PI * 2);
      ctx.fillStyle = pal.ok;
      ctx.globalAlpha = 0.18;
      ctx.fill();
      ctx.globalAlpha = 1;

      ctx.beginPath();
      ctx.arc(px, py, 6.5, 0, Math.PI * 2);
      ctx.fillStyle = pal.ok;
      ctx.fill();
      ctx.lineWidth = 2;
      ctx.strokeStyle = pal.bgCard;
      ctx.stroke();

      const label = hit.pin.title.slice(0, 28);
      ctx.font = '600 11.5px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
      const tw = ctx.measureText(label).width;
      ctx.fillStyle = pal.bgCard;
      ctx.globalAlpha = 0.88;
      ctx.fillRect(px + 10, py - 10, tw + 8, 18);
      ctx.globalAlpha = 1;
      ctx.fillStyle = pal.ink;
      ctx.fillText(label, px + 14, py + 3);
    }
  }

  $effect(() => {
    void refreshMapsAndPins();
    let unlisten: UnlistenFn | null = null;
    void listen<DownloadProgressEvent>("ark://download-progress", (evt) => {
      if (evt.payload.package_id === "ark:pkg:maps.protomaps.firenze") {
        dlProgress = evt.payload;
      }
    }).then((fn) => (unlisten = fn));
    return () => {
      if (unlisten) unlisten();
    };
  });

  $effect(() => {
    if (!stageEl) return;
    const sync = () => {
      if (!stageEl) return;
      const r = stageEl.getBoundingClientRect();
      if (r.width > 40) viewW = Math.round(r.width);
      if (r.height > 40) viewH = Math.round(r.height);
    };
    sync();
    const ro = new ResizeObserver(sync);
    ro.observe(stageEl);
    return () => ro.disconnect();
  });

  $effect(() => {
    viewW;
    viewH;
    lat;
    lon;
    zoom;
    radiusKm;
    nearby;
    themeStore.activePalette;
    drawMapCanvas();
  });
</script>

<div class="maps-layout">
  <aside class="maps-sidebar">
    <div class="side-head">
      <ArkIcon name="map-layers" size={18} {motionTier} />
      <div>
        <strong>Offline Maps</strong>
        <div class="sub">Zero-copy PMTiles v3 &amp; geo pins</div>
      </div>
    </div>

    {#if mountedMaps.length === 0}
      <div class="starter-card">
        <strong>No map downloaded yet</strong>
        <p>Download the verified <b>Florence Vector Map (6.3 MB)</b> to test offline maps immediately.</p>

        {#if dlProgress && downloadingStarter}
          <div class="dl-mini">
            <div class="dl-track">
              <div class="dl-fill" style="width: {Math.max(4, dlProgress.percent)}%"></div>
            </div>
            <span class="ark-mono">{dlProgress.percent.toFixed(0)}% · {dlProgress.stage}</span>
          </div>
        {:else}
          <button
            type="button"
            class="ark-btn-primary"
            style="width:100%;justify-content:center"
            disabled={downloadingStarter}
            onclick={downloadStarterMap}
          >
            <ArkIcon name="act-download" size={14} {motionTier} />
            Download Starter Map
          </button>
        {/if}
      </div>
    {:else}
      <div class="sec-box">
        <span class="sec-lbl">Mounted Archives ({mountedMaps.length})</span>
        {#each mountedMaps as m}
          <div class="mounted-row">
            <ArkIcon name="map-layers" size={14} {motionTier} />
            <strong>{m.map_id}</strong>
            <span class="ark-mono">z{m.min_zoom}–{m.max_zoom}</span>
          </div>
        {/each}
      </div>
    {/if}

    <div class="sec-box">
      <span class="sec-lbl">Quick Jump</span>
      <div class="presets">
        {#each PRESETS as p}
          <button type="button" class="ark-btn" onclick={() => applyPreset(p)}>
            {p.label}
          </button>
        {/each}
      </div>
    </div>

    <div class="sec-box">
      <span class="sec-lbl">Coordinates &amp; Radius</span>
      <div class="coord-grid">
        <input type="number" step="0.01" bind:value={lat} placeholder="Lat" />
        <input type="number" step="0.01" bind:value={lon} placeholder="Lon" />
      </div>
      <div class="coord-grid">
        <input type="number" step="10" bind:value={radiusKm} placeholder="km" />
        <button type="button" class="ark-btn-primary" onclick={refreshMapsAndPins}>
          Scan Pins
        </button>
      </div>
    </div>

    <div class="sec-box">
      <div style="display:flex;justify-content:space-between;align-items:center">
        <span class="sec-lbl">Nearby Articles ({nearby.length})</span>
        <button
          type="button"
          class="ark-btn"
          style="padding:2px 7px;font-size:11px"
          onclick={() => (showPinForm = !showPinForm)}
        >
          + Pin Here
        </button>
      </div>

      {#if showPinForm}
        <div class="pin-form">
          <input bind:value={pinTitle} placeholder="Pin title…" />
          <input bind:value={pinEntry} class="ark-mono" placeholder="notes/..." />
          <button type="button" class="ark-btn-primary" onclick={savePinHere}>Save Pin</button>
        </div>
      {/if}

      <div class="pin-list">
        {#each nearby as hit}
          <button
            type="button"
            class="pin-row"
            onclick={(e) =>
              workspaceStore.openDocument(
                hit.pin.package_id,
                hit.pin.entry_path,
                hit.pin.title,
                e.shiftKey ? "split" : "current",
              )}
          >
            <ArkIcon name="node-place" size={14} {motionTier} />
            <span class="p-name">{hit.pin.title}</span>
            <span class="ark-mono p-dist">{hit.distance_km.toFixed(0)}km</span>
          </button>
        {:else}
          <small style="color:var(--ark-ink-muted)">
            No pinned articles in range. Add <code>geo:lat,lon</code> in any note or click <b>+ Pin Here</b>.
          </small>
        {/each}
      </div>
    </div>

    <details class="mount-local">
      <summary>Mount local .pmtiles file…</summary>
      <div style="display:grid;gap:6px;margin-top:7px">
        <input bind:value={mapId} placeholder="Map ID (e.g. caucasus)" />
        <input bind:value={mapPath} placeholder="Path to .pmtiles…" />
        <button type="button" class="ark-btn" onclick={mountLocalPmtiles}>Mount File</button>
      </div>
    </details>

    {#if statusMsg}
      <div class="side-status">{statusMsg}</div>
    {/if}
  </aside>

  <main bind:this={stageEl} class="map-stage">
    <canvas
      bind:this={canvasEl}
      style="width: 100%; height: {viewH}px;"
      class={["map-canvas", isPanning && "panning"]}
      onpointerdown={handlePointerDown}
      onwheel={handleWheel}
    ></canvas>

    <div class="map-hud ark-mono">
      {lat.toFixed(4)}, {lon.toFixed(4)} · radius {radiusKm} km · drag to pan · scroll to zoom
    </div>

    <div class="zoom-hud">
      <button type="button" onclick={() => (zoom = Math.min(12, zoom * 1.25))}>+</button>
      <span class="ark-mono">{zoom.toFixed(1)}×</span>
      <button type="button" onclick={() => (zoom = Math.max(0.25, zoom * 0.8))}>−</button>
      <button type="button" onclick={() => (zoom = 1)}>Reset</button>
    </div>
  </main>
</div>

<style>
  .maps-layout {
    height: 100%;
    display: grid;
    grid-template-columns: 290px 1fr;
    overflow: hidden;
  }
  .maps-sidebar {
    border-right: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    padding: 13px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    overflow-y: auto;
  }
  .side-head {
    display: flex;
    align-items: center;
    gap: 9px;
  }
  .sub {
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .starter-card {
    padding: 12px;
    background: var(--ark-bg-card);
    border: 1.5px dashed var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    display: grid;
    gap: 8px;
    font-size: 12px;
  }
  .starter-card p {
    margin: 0;
    color: var(--ark-ink-muted);
    line-height: 1.45;
  }
  .dl-mini {
    display: grid;
    gap: 4px;
    font-size: 11px;
  }
  .dl-track {
    height: 7px;
    background: var(--ark-bg-elev);
    border-radius: 99px;
    overflow: hidden;
    border: 1px solid var(--ark-line);
  }
  .dl-fill {
    height: 100%;
    background: var(--ark-accent);
  }
  .sec-box {
    display: grid;
    gap: 6px;
  }
  .sec-lbl {
    font-size: 10.5px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--ark-ink-muted);
  }
  .mounted-row {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 6px 9px;
    background: color-mix(in srgb, var(--ark-ok) 12%, var(--ark-bg-card));
    border: 1px solid var(--ark-ok);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
  }
  .mounted-row strong {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .presets button {
    font-size: 11.5px;
    padding: 4px 9px;
  }
  .coord-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 5px;
  }
  .pin-form {
    display: grid;
    gap: 5px;
    padding: 8px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .pin-list {
    display: grid;
    gap: 4px;
  }
  .pin-row {
    width: 100%;
    padding: 6px 8px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
    text-align: left;
  }
  .p-name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .p-dist {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
  }
  .mount-local {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .mount-local summary {
    cursor: pointer;
  }
  .side-status {
    padding: 7px 10px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    font-size: 11.5px;
  }
  .map-stage {
    position: relative;
    height: 100%;
    overflow: hidden;
    background: var(--ark-bg-card);
  }
  .map-canvas {
    display: block;
    cursor: grab;
    touch-action: none;
  }
  .map-canvas.panning {
    cursor: grabbing;
  }
  .map-hud {
    position: absolute;
    left: 12px;
    bottom: 12px;
    font-size: 11px;
    padding: 4px 10px;
    border-radius: var(--ark-radius-sm);
    background: color-mix(in srgb, var(--ark-bg-elev) 90%, transparent);
    border: 1px solid var(--ark-line-strong);
    color: var(--ark-ink-muted);
    pointer-events: none;
  }
  .zoom-hud {
    position: absolute;
    right: 12px;
    bottom: 12px;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 4px 6px;
    border-radius: var(--ark-radius-sm);
    background: color-mix(in srgb, var(--ark-bg-elev) 92%, transparent);
    border: 1px solid var(--ark-line-strong);
  }
  .zoom-hud button {
    padding: 3px 8px;
    font-size: 12px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: 5px;
  }
  .zoom-hud span {
    font-size: 11px;
    min-width: 38px;
    text-align: center;
  }
  @media (max-width: 720px) {
    .maps-layout {
      grid-template-columns: 1fr;
    }
    .maps-sidebar {
      max-height: 240px;
      border-right: 0;
      border-bottom: 1px solid var(--ark-line);
    }
  }
</style>
