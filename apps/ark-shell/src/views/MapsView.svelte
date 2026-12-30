<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { pickOpenFile } from "../lib/dialogs";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    DecodedMapViewport,
    DownloadProgressEvent,
    MotionTier,
    PmTilesHeaderInfo,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";
  import SidebarResizer from "../components/SidebarResizer.svelte";

  interface Props {
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { motionTier, onRefreshEngine }: Props = $props();

  let mountedMaps = $state<PmTilesHeaderInfo[]>([]);
  let vectorViewport = $state<DecodedMapViewport | null>(null);
  let vectorTimer: ReturnType<typeof setTimeout> | null = null;
  let vectorSeq = 0;
  let downloadingStarter = $state(false);
  let dlProgress = $state<DownloadProgressEvent | null>(null);

  let lat = $state(43.7696);
  let lon = $state(11.2558);
  let zoom = $state(1);
  let radiusKm = $state(180);
  let dropPinMode = $state(false);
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
  let mobileControlsOpen = $state(false);
  let sidebarWidth = $state(
    Math.min(520, Math.max(260, Number(typeof localStorage !== "undefined" ? localStorage.getItem("ark.sidebar.maps") : 0) || 320)),
  );

  const PRESETS = [
    { label: "Florence", lat: 43.7696, lon: 11.2558, radius: 35 },
    { label: "London", lat: 51.5074, lon: -0.1278, radius: 90 },
    { label: "Tokyo", lat: 35.6762, lon: 139.6503, radius: 100 },
    { label: "Europe", lat: 47.5, lon: 13.5, radius: 1600 },
    { label: "World", lat: 22, lon: 12, radius: 8500 },
  ];

  // Simplified offline continental coastline polygons [lon, lat][] for instant cartographic orientation
  const WORLD_LANDMASSES: [number, number][][] = [
    // North America
    [[-168, 66], [-140, 70], [-95, 72], [-62, 62], [-53, 47], [-75, 35], [-81, 25], [-97, 26], [-90, 21], [-83, 9], [-105, 20], [-117, 32], [-124, 48], [-150, 60], [-168, 66]],
    // South America
    [[-78, 9], [-62, 11], [-35, -6], [-39, -18], [-53, -34], [-68, -55], [-75, -48], [-71, -30], [-77, -12], [-81, -4], [-78, 9]],
    // Greenland
    [[-52, 60], [-22, 70], [-18, 81], [-56, 82], [-70, 76], [-52, 60]],
    // Eurasia
    [[-9, 37], [-9, 43], [-2, 44], [-4, 48], [4, 52], [9, 55], [10, 58], [5, 61], [16, 69], [30, 71], [65, 73], [105, 77], [145, 71], [178, 66], [160, 54], [141, 52], [131, 43], [122, 37], [121, 23], [108, 12], [103, 2], [98, 16], [88, 22], [78, 8], [68, 23], [56, 26], [50, 30], [59, 22], [44, 12], [35, 28], [35, 36], [27, 37], [23, 38], [20, 40], [18, 40], [16, 38], [14, 41], [12, 42], [10, 44], [6, 43], [3, 42], [-2, 36], [-9, 37]],
    // Great Britain
    [[-5, 50], [1, 51], [0, 54], [-3, 58], [-6, 57], [-5, 50]],
    // Africa
    [[-17, 15], [-6, 35], [10, 37], [32, 31], [43, 12], [51, 12], [41, -2], [40, -15], [33, -26], [20, -35], [12, -17], [9, 4], [-8, 5], [-17, 15]],
    // Madagascar
    [[44, -25], [47, -25], [50, -13], [47, -16], [44, -25]],
    // Australia
    [[114, -22], [129, -12], [142, -11], [153, -27], [147, -39], [131, -32], [115, -34], [114, -22]],
    // Japan
    [[130, 32], [136, 35], [141, 41], [140, 43], [135, 36], [130, 32]],
  ];

  function fmtBytes(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    return `${Math.max(1, Math.round(b / 1024))} KiB`;
  }

  async function refreshMapsAndPins() {
    try {
      mountedMaps = await invoke<PmTilesHeaderInfo[]>("list_mounted_maps");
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

  function focusMountedMap(m: PmTilesHeaderInfo) {
    const b = m.bounds;
    if (b && (b.max_lon !== b.min_lon || b.max_lat !== b.min_lat)) {
      lat = Number(((b.min_lat + b.max_lat) / 2).toFixed(4));
      lon = Number(((b.min_lon + b.max_lon) / 2).toFixed(4));
      const spanLatKm = Math.max(8, Math.abs(b.max_lat - b.min_lat) * 111);
      radiusKm = Math.round(Math.min(9000, Math.max(15, spanLatKm * 0.9)));
    } else if (b) {
      lat = Number(b.center_lat.toFixed(4));
      lon = Number(b.center_lon.toFixed(4));
    }
    zoom = 1;
    void refreshMapsAndPins();
    statusMsg = `Focused "${m.map_id.replace("ark:pkg:", "")}" (${m.addressed_tiles_count.toLocaleString()} tiles, z${m.min_zoom}–z${m.max_zoom}).`;
  }

  async function downloadStarterMap() {
    downloadingStarter = true;
    statusMsg = "Downloading Protomaps Florence Vector Map (6.3 MB)…";
    try {
      await invoke("install_overlay_package", {
        packageId: "ark:pkg:maps.protomaps.firenze",
      });
      await onRefreshEngine();
      await refreshMapsAndPins();
      if (mountedMaps[0]) {
        focusMountedMap(mountedMaps[0]);
      } else {
        lat = 43.7696;
        lon = 11.2558;
        radiusKm = 35;
      }
      statusMsg = "Florence offline vector map (.pmtiles v3) mounted & ready!";
    } catch (err) {
      statusMsg = `Download failed: ${String(err)}`;
    } finally {
      downloadingStarter = false;
      dlProgress = null;
    }
  }

  async function browsePmtilesFile() {
    const picked = await pickOpenFile(
      "Select Offline PMTiles v3 Archive (.pmtiles)",
      "PMTiles v3 Map",
      ["pmtiles"],
    );
    if (picked) {
      mapPath = picked;
      const base = picked
        .split(/[\\/]/)
        .filter(Boolean)
        .pop()
        ?.replace(/\.pmtiles$/i, "")
        .toLowerCase()
        .replace(/[^a-z0-9._-]+/g, ".");
      if (base) mapId = `maps.${base.slice(0, 24)}`;
    }
  }

  async function mountLocalPmtiles() {
    if (!mapId.trim() || !mapPath.trim()) return;
    try {
      const info = await invoke<PmTilesHeaderInfo>("mount_pmtiles_map", {
        mapId: mapId.trim(),
        path: mapPath.trim(),
      });
      mapPath = "";
      await onRefreshEngine();
      await refreshMapsAndPins();
      focusMountedMap(info);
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
      dropPinMode = false;
      await refreshMapsAndPins();
      statusMsg = `Pinned location at ${lat.toFixed(4)}, ${lon.toFixed(4)}.`;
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
    const baseSpanDeg = Math.max(0.004, (Number(radiusKm) / 111.0) * 2.4);
    return baseSpanDeg / (Math.min(viewW, viewH) * Math.max(zoom, 0.25));
  }

  function scheduleVectorViewportFetch(immediate = false) {
    if (vectorTimer) clearTimeout(vectorTimer);
    if (mountedMaps.length === 0) {
      vectorViewport = null;
      return;
    }
    const run = async () => {
      const seq = ++vectorSeq;
      const dpp = degreesPerPixel();
      try {
        const decoded = await invoke<DecodedMapViewport>("query_vector_map_viewport", {
          centerLat: Number(lat),
          centerLon: Number(lon),
          latSpanDeg: viewH * dpp,
          lonSpanDeg: viewW * dpp,
        });
        if (seq === vectorSeq) {
          vectorViewport = decoded;
          drawMapCanvas();
        }
      } catch {}
    };
    if (immediate) {
      void run();
    } else {
      vectorTimer = setTimeout(() => void run(), 90);
    }
  }

  function lonToX(targetLon: number, dpp: number): number {
    return viewW / 2 + (targetLon - lon) / dpp;
  }

  function latToY(targetLat: number, dpp: number): number {
    return viewH / 2 - (targetLat - lat) / dpp;
  }

  function handlePointerDown(e: PointerEvent) {
    if (e.button !== 0 || !canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const dpp = degreesPerPixel();

    if (dropPinMode) {
      const clickedLon = Math.max(-180, Math.min(180, lon + (sx - viewW / 2) * dpp));
      const clickedLat = Math.max(-85, Math.min(85, lat - (sy - viewH / 2) * dpp));
      lat = Number(clickedLat.toFixed(4));
      lon = Number(clickedLon.toFixed(4));
      showPinForm = true;
      dropPinMode = false;
      void refreshMapsAndPins();
      statusMsg = `Selected ${lat}, ${lon} — enter a title on the left and click Save Pin.`;
      return;
    }

    // Check pin click first
    for (const hit of nearby) {
      const px = lonToX(hit.pin.lon, dpp);
      const py = latToY(hit.pin.lat, dpp);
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
    const next = zoom * (e.deltaY < 0 ? 1.24 : 0.8);
    zoom = Math.min(220, Math.max(0.25, Number(next.toFixed(2))));
    scheduleVectorViewportFetch(false);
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

    const dpp = degreesPerPixel();

    // 1. Offline continental coastline silhouettes for geographic orientation
    ctx.fillStyle = pal.bgElev;
    ctx.strokeStyle = pal.lineStrong;
    ctx.lineWidth = 1.25;
    for (const poly of WORLD_LANDMASSES) {
      if (poly.length < 3) continue;
      ctx.beginPath();
      poly.forEach(([pLon, pLat], idx) => {
        const x = lonToX(pLon, dpp);
        const y = latToY(pLat, dpp);
        if (idx === 0) ctx.moveTo(x, y);
        else ctx.lineTo(x, y);
      });
      ctx.closePath();
      ctx.fill();
      ctx.stroke();
    }

    // 2. Coordinate graticule
    const rawStep = dpp * 85;
    const niceSteps = [0.01, 0.02, 0.05, 0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30];
    const degStep = niceSteps.find((s) => s >= rawStep) ?? 30;

    ctx.strokeStyle = pal.line;
    ctx.lineWidth = 0.85;
    ctx.fillStyle = pal.inkMuted;
    ctx.font = "10px ui-monospace, Consolas, monospace";

    const minLon = lon - (viewW / 2) * dpp;
    const maxLon = lon + (viewW / 2) * dpp;
    for (let gLon = Math.floor(minLon / degStep) * degStep; gLon <= maxLon; gLon += degStep) {
      const x = lonToX(gLon, dpp);
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x, viewH);
      ctx.stroke();
      ctx.fillText(`${gLon.toFixed(degStep < 1 ? 2 : 0)}°`, x + 4, 14);
    }

    const minLat = lat - (viewH / 2) * dpp;
    const maxLat = lat + (viewH / 2) * dpp;
    for (let gLat = Math.floor(minLat / degStep) * degStep; gLat <= maxLat; gLat += degStep) {
      const y = latToY(gLat, dpp);
      ctx.beginPath();
      ctx.moveTo(0, y);
      ctx.lineTo(viewW, y);
      ctx.stroke();
      ctx.fillText(`${gLat.toFixed(degStep < 1 ? 2 : 0)}°`, 6, y - 4);
    }

    // 3. Real decoded MVT vector polygons, streets, rivers & city labels from mounted .pmtiles!
    if (vectorViewport && vectorViewport.tiles_decoded > 0) {
      for (const poly of vectorViewport.polygons) {
        ctx.beginPath();
        for (const ring of poly.rings) {
          ring.forEach(([pLon, pLat], idx) => {
            const x = lonToX(pLon, dpp);
            const y = latToY(pLat, dpp);
            if (idx === 0) ctx.moveTo(x, y);
            else ctx.lineTo(x, y);
          });
          ctx.closePath();
        }
        if (poly.kind === "water") {
          ctx.fillStyle = pal.isDark ? "rgba(64, 132, 178, 0.34)" : "rgba(74, 148, 196, 0.28)";
          ctx.fill();
        } else if (poly.kind === "park") {
          ctx.fillStyle = pal.ok;
          ctx.globalAlpha = 0.16;
          ctx.fill();
          ctx.globalAlpha = 1;
        } else if (poly.kind === "building") {
          ctx.fillStyle = pal.lineStrong;
          ctx.globalAlpha = 0.34;
          ctx.fill();
          ctx.strokeStyle = pal.lineStrong;
          ctx.lineWidth = 0.65;
          ctx.globalAlpha = 0.55;
          ctx.stroke();
          ctx.globalAlpha = 1;
        }
      }

      for (const line of vectorViewport.lines) {
        if (line.points.length < 2) continue;
        ctx.beginPath();
        line.points.forEach(([pLon, pLat], idx) => {
          const x = lonToX(pLon, dpp);
          const y = latToY(pLat, dpp);
          if (idx === 0) ctx.moveTo(x, y);
          else ctx.lineTo(x, y);
        });
        if (line.kind === "highway") {
          ctx.strokeStyle = pal.warn;
          ctx.lineWidth = 2.2;
          ctx.globalAlpha = 0.9;
        } else if (line.kind === "major_road") {
          ctx.strokeStyle = pal.inkMuted;
          ctx.lineWidth = 1.55;
          ctx.globalAlpha = 0.82;
        } else if (line.kind === "waterway") {
          ctx.strokeStyle = pal.isDark ? "rgba(76, 152, 204, 0.7)" : "rgba(56, 128, 180, 0.65)";
          ctx.lineWidth = 1.4;
          ctx.globalAlpha = 1;
        } else if (line.kind === "boundary" || line.kind === "rail") {
          ctx.setLineDash([4, 3]);
          ctx.strokeStyle = pal.lineStrong;
          ctx.lineWidth = 1.1;
          ctx.globalAlpha = 0.75;
        } else {
          ctx.strokeStyle = pal.lineStrong;
          ctx.lineWidth = 0.95;
          ctx.globalAlpha = 0.75;
        }
        ctx.stroke();
        ctx.setLineDash([]);
        ctx.globalAlpha = 1;
      }

      const labelBoxes: { x1: number; y1: number; x2: number; y2: number }[] = [];
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      for (const lbl of vectorViewport.labels) {
        const lx = lonToX(lbl.lon, dpp);
        const ly = latToY(lbl.lat, dpp);
        if (lx < 24 || lx > viewW - 24 || ly < 18 || ly > viewH - 18) continue;
        const isMajor = lbl.kind === "city";
        ctx.font = isMajor
          ? '700 12px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
          : '600 10.5px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif';
        const tw = ctx.measureText(lbl.name).width + 8;
        const th = 15;
        const box = { x1: lx - tw / 2, y1: ly - th / 2, x2: lx + tw / 2, y2: ly + th / 2 };
        if (
          labelBoxes.some(
            (b) => !(box.x2 < b.x1 || box.x1 > b.x2 || box.y2 < b.y1 || box.y1 > b.y2),
          )
        ) {
          continue;
        }
        labelBoxes.push(box);
        ctx.fillStyle = pal.bgCard;
        ctx.globalAlpha = 0.82;
        ctx.fillRect(box.x1, box.y1, tw, th);
        ctx.globalAlpha = 1;
        ctx.fillStyle = isMajor ? pal.ink : pal.inkMuted;
        ctx.fillText(lbl.name, lx, ly);
      }
      ctx.textAlign = "start";
      ctx.textBaseline = "alphabetic";
    }

    // 3b. Highlighted PMTiles v3 archive coverage bounding boxes!
    for (const m of mountedMaps) {
      const b = m.bounds;
      if (!b) continue;
      const x1 = lonToX(b.min_lon, dpp);
      const x2 = lonToX(b.max_lon, dpp);
      const y1 = latToY(b.max_lat, dpp);
      const y2 = latToY(b.min_lat, dpp);
      const rw = Math.max(10, x2 - x1);
      const rh = Math.max(10, y2 - y1);

      ctx.fillStyle = pal.ok;
      ctx.globalAlpha = 0.11;
      ctx.fillRect(x1, y1, rw, rh);
      ctx.globalAlpha = 0.85;
      ctx.strokeStyle = pal.ok;
      ctx.lineWidth = 1.6;
      ctx.strokeRect(x1, y1, rw, rh);
      ctx.globalAlpha = 1;

      const tag = `${m.map_id.replace("ark:pkg:", "")} (z${m.min_zoom}–${m.max_zoom})`;
      ctx.font = '600 10.5px ui-monospace, Consolas, monospace';
      ctx.fillStyle = pal.ok;
      ctx.fillText(tag, Math.max(8, x1 + 5), Math.max(26, y1 + 14));
    }

    // 4. Center search radius ring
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

    // 5. Spatial knowledge pins
    for (const hit of nearby) {
      const px = lonToX(hit.pin.lon, dpp);
      const py = latToY(hit.pin.lat, dpp);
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
      ctx.globalAlpha = 0.9;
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
    lat;
    lon;
    zoom;
    radiusKm;
    mountedMaps.length;
    scheduleVectorViewportFetch(false);
  });

  $effect(() => {
    viewW;
    viewH;
    lat;
    lon;
    zoom;
    radiusKm;
    nearby;
    mountedMaps;
    vectorViewport;
    themeStore.activePalette;
    drawMapCanvas();
  });
</script>

<div class={["maps-layout", themeStore.isMobile && "is-mobile"]} style="--sidebar-w: {sidebarWidth}px;">
  {#if themeStore.isMobile && mobileControlsOpen}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="drawer-backdrop" onclick={() => (mobileControlsOpen = false)}></div>
  {/if}

  <aside class={["maps-sidebar", themeStore.isMobile && "mobile-drawer", mobileControlsOpen && "open"]}>
    <div class="side-head">
      <ArkIcon name="map-layers" size={18} {motionTier} />
      <div style="flex:1">
        <strong>Offline Maps</strong>
        <div class="sub">Zero-copy PMTiles v3 &amp; geo pins</div>
      </div>
      {#if themeStore.isMobile}
        <button
          type="button"
          class="ark-btn"
          style="padding:4px 6px"
          aria-label="Close map controls"
          onclick={() => (mobileControlsOpen = false)}
        >
          <ArkIcon name="ui-close" size={13} motionTier="off" />
        </button>
      {/if}
    </div>

    {#if mountedMaps.length === 0}
      <div class="starter-card">
        <strong>No .pmtiles region mounted yet</strong>
        <p>Download the verified <b>Florence Vector Map (6.3 MB)</b> or browse any local <code>.pmtiles</code> archive.</p>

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
        <span class="sec-lbl">Mounted PMTiles ({mountedMaps.length}) — Click to Focus</span>
        {#each mountedMaps as m (m.map_id)}
          <button
            type="button"
            class="mounted-row"
            title="Click to center map on this archive's coverage bounds"
            onclick={() => focusMountedMap(m)}
          >
            <ArkIcon name="map-layers" size={14} {motionTier} />
            <div style="flex:1;min-width:0;text-align:left">
              <strong style="display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">
                {m.map_id.replace("ark:pkg:", "")}
              </strong>
              <span class="ark-mono" style="font-size:10.5px;opacity:0.8">
                {fmtBytes(m.archive_bytes)} · {m.addressed_tiles_count.toLocaleString()} tiles · z{m.min_zoom}–{m.max_zoom}
              </span>
            </div>
          </button>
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
      <span class="sec-lbl">Coordinates &amp; Radius (km)</span>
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
      <div style="display:flex;justify-content:space-between;align-items:center;gap:6px;flex-wrap:wrap">
        <span class="sec-lbl">Nearby Articles ({nearby.length})</span>
        <div style="display:flex;gap:4px;flex-wrap:wrap">
          <button
            type="button"
            class={["ark-btn", dropPinMode && "pin-mode-active"]}
            style="padding:2px 7px;font-size:11px"
            title="Click anywhere on the map canvas to drop a pin"
            onclick={() => (dropPinMode = !dropPinMode)}
          >
            {dropPinMode ? "Click Map…" : "Pick on Map"}
          </button>
          <button
            type="button"
            class="ark-btn"
            style="padding:2px 7px;font-size:11px"
            onclick={() => (showPinForm = !showPinForm)}
          >
            + Pin
          </button>
        </div>
      </div>

      {#if showPinForm}
        <div class="pin-form">
          <input bind:value={pinTitle} placeholder="Pin label / title…" />
          <input bind:value={pinEntry} class="ark-mono" placeholder="notes/..." />
          <button type="button" class="ark-btn-primary" onclick={savePinHere}>
            Save Pin ({lat.toFixed(2)}, {lon.toFixed(2)})
          </button>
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
            No pinned articles in range. Click <b>Pick on Map</b> or add <code>geo:lat,lon</code> in any Vault note.
          </small>
        {/each}
      </div>
    </div>

    <details class="mount-local">
      <summary>Mount local .pmtiles file…</summary>
      <div style="display:grid;gap:6px;margin-top:7px">
        <div style="display:flex;gap:5px">
          <input bind:value={mapPath} placeholder="Path to .pmtiles…" style="flex:1;min-width:0" />
          <button type="button" class="ark-btn" style="padding:4px 8px;font-size:11.5px" onclick={browsePmtilesFile}>
            Browse…
          </button>
        </div>
        <input bind:value={mapId} placeholder="Map ID (e.g. maps.region)" />
        <button type="button" class="ark-btn-primary" onclick={mountLocalPmtiles}>Mount File</button>
      </div>
    </details>

    {#if statusMsg}
      <div class="side-status">{statusMsg}</div>
    {/if}
  </aside>

  {#if !themeStore.isMobile}
    <SidebarResizer
      width={sidebarWidth}
      minWidth={260}
      maxWidth={520}
      defaultWidth={320}
      storageKey="ark.sidebar.maps"
      label="Resize offline maps sidebar"
      onResize={(w) => (sidebarWidth = w)}
    />
  {/if}

  <main bind:this={stageEl} class="map-stage">
    {#if themeStore.isMobile}
      <button
        type="button"
        class="mobile-map-btn"
        onclick={() => (mobileControlsOpen = !mobileControlsOpen)}
      >
        <ArkIcon name="ui-sidebar" size={14} {motionTier} />
        Controls &amp; Pins ({nearby.length})
      </button>
    {/if}

    <canvas
      bind:this={canvasEl}
      style="width: 100%; height: {viewH}px;"
      class={["map-canvas", isPanning && "panning", dropPinMode && "crosshair"]}
      onpointerdown={handlePointerDown}
      onwheel={handleWheel}
    ></canvas>

    <div class="map-hud ark-mono">
      {#if dropPinMode}
        Tap map to drop pin
      {:else if themeStore.isMobile}
        {lat.toFixed(3)}, {lon.toFixed(3)} · {radiusKm}km
      {:else}
        {lat.toFixed(4)}, {lon.toFixed(4)} · radius {radiusKm} km · drag to pan · scroll to zoom
      {/if}
    </div>

    <div class="zoom-hud">
      <button type="button" onclick={() => (zoom = Math.min(220, Number((zoom * 1.35).toFixed(2))))}>+</button>
      <span class="ark-mono">
        {vectorViewport && vectorViewport.tiles_decoded > 0 ? `z${vectorViewport.tile_zoom}` : `${zoom.toFixed(1)}×`}
      </span>
      <button type="button" onclick={() => (zoom = Math.max(0.25, Number((zoom * 0.74).toFixed(2))))}>−</button>
      <button type="button" onclick={() => (zoom = 1)}>Reset</button>
    </div>
  </main>
</div>

<style>
  .maps-layout {
    height: 100%;
    display: flex;
    overflow: hidden;
    position: relative;
  }
  .drawer-backdrop {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.36);
    z-index: 24;
  }
  .maps-sidebar.mobile-drawer {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    width: min(305px, 86vw);
    max-height: none;
    z-index: 25;
    border-right: 1px solid var(--ark-line-strong);
    box-shadow: 16px 0 38px rgba(0, 0, 0, 0.28);
    transform: translateX(-104%);
    transition: transform 0.18s ease;
  }
  .maps-sidebar.mobile-drawer.open {
    transform: translateX(0);
  }
  .mobile-map-btn {
    position: absolute;
    top: 10px;
    left: 10px;
    z-index: 18;
    padding: 6px 11px;
    font-size: 12px;
    font-weight: 600;
    background: color-mix(in srgb, var(--ark-bg-card) 94%, transparent);
    border: 1px solid var(--ark-line-strong);
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.18);
  }
  .maps-sidebar {
    width: var(--sidebar-w, 320px);
    min-width: 0;
    flex-shrink: 0;
    background: var(--ark-bg-elev);
    padding: 13px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    overflow-y: auto;
    overflow-x: hidden;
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
    min-width: 0;
  }
  .sec-lbl {
    font-size: 10.5px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--ark-ink-muted);
  }
  .mounted-row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 9px;
    background: color-mix(in srgb, var(--ark-ok) 12%, var(--ark-bg-card));
    border: 1px solid var(--ark-ok);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
  }
  .pin-mode-active {
    background: var(--ark-accent) !important;
    color: var(--ark-accent-fg) !important;
    border-color: var(--ark-accent) !important;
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
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 5px;
    min-width: 0;
  }
  .coord-grid input,
  .coord-grid button,
  .pin-form input,
  .pin-form button {
    min-width: 0;
    width: 100%;
    justify-content: center;
  }
  .pin-form {
    display: grid;
    gap: 5px;
    padding: 8px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    min-width: 0;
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
    flex: 1;
    min-width: 0;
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
  .map-canvas.crosshair {
    cursor: crosshair;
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
    .maps-layout:not(.is-mobile) {
      flex-direction: column;
    }
    .maps-layout:not(.is-mobile) .maps-sidebar {
      width: 100%;
      max-height: 240px;
      border-bottom: 1px solid var(--ark-line);
    }
  }
</style>
