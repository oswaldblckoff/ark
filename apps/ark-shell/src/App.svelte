<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import GraphCanvas, { type GraphNode, type GraphSubgraph } from "./GraphCanvas.svelte";

  type WorkspaceMode = "library" | "atlas" | "vault_learn" | "toolbox";
  type ResourceMode = "eco" | "balanced" | "performance" | "custom";
  type SearchMode = "exact" | "lexical" | "hybrid";
  type OptionalModuleId =
    | "full_text_search"
    | "knowledge_graph"
    | "offline_maps"
    | "personal_vault"
    | "learn_flashcards"
    | "offline_toolbox";

  interface BudgetMeter {
    used_bytes: number;
    limit_bytes: number;
    utilization_permille: number;
    within_budget: boolean;
  }

  interface BudgetReport {
    storage: BudgetMeter;
    staging: BudgetMeter;
    ram: BudgetMeter;
    background_jobs_allowed: boolean;
  }

  interface EngineSnapshot {
    engine_version: string;
    active_mode: WorkspaceMode;
    resource_mode: ResourceMode;
    form_factor: "desktop" | "phone" | "tablet" | "embedded";
    motion_tier: "off" | "essential" | "full_tactile";
    porter_lan_active: boolean;
    installed_package_count: number;
    mounted_reader_count: number;
    mounted_map_count: number;
    indexed_package_count: number;
    catalog_document_count: number;
    graph_node_count: number;
    graph_edge_count: number;
    flashcard_total_count: number;
    flashcard_due_count: number;
    micro_format_version: number;
    budget_report: BudgetReport;
  }

  type TargetDeviceClass = "desktop" | "mobile_android" | "mobile_ios" | "usb_portable" | "esp32_micro";

  interface PorterBudgetPreview {
    total_bundle_bytes: number;
    estimated_target_ram_bytes: number;
    recommended_mode: ResourceMode;
    storage_meter: BudgetMeter;
    ram_meter: BudgetMeter;
    fits_target: boolean;
    warnings: string[];
  }

  interface HardwareTelemetry {
    total_ram_bytes: number;
    available_ram_bytes: number;
    total_disk_bytes: number;
    free_disk_bytes: number;
    logical_cpu_cores: number;
  }

  interface OverlayPackageManifest {
    package_id: string;
    name: string;
    version: string;
    category: string;
    download_bytes: number;
    estimated_index_bytes: number;
    license_spdx: string;
  }

  interface InstallationPlan {
    total_download_bytes: number;
    projected_persistent_bytes: number;
    peak_staging_bytes: number;
    estimated_peak_ram_bytes: number;
    budget_report: BudgetReport;
    can_proceed: boolean;
    warnings: string[];
  }

  interface NormalizedDocument {
    document_id: string;
    package_id: string;
    title: string;
    entry_path: string;
    safe_html: string;
    provenance: {
      format: "zim" | "markdown" | "epub" | "pdf";
      source_title: string;
      license: string | null;
    };
  }

  interface FusedSearchResult {
    document_id: string;
    package_id: string;
    entry_path: string;
    title: string;
    snippet: string;
    language: string;
    rrf_score: number;
    match_signals: string[];
  }

  const ALL_MODULES: { id: OptionalModuleId; label: string }[] = [
    { id: "full_text_search", label: "Full-Text Search" },
    { id: "knowledge_graph", label: "Knowledge Graph" },
    { id: "offline_maps", label: "Vector Maps" },
    { id: "personal_vault", label: "Personal Vault & Clipper" },
    { id: "learn_flashcards", label: "Learn (FSRS)" },
    { id: "offline_toolbox", label: "Offline Toolbox" },
  ];

  let snapshot = $state<EngineSnapshot | null>(null);
  let hardware = $state<HardwareTelemetry | null>(null);
  let catalog = $state<OverlayPackageManifest[]>([]);
  let selectedPkgIds = $state<string[]>(["ark:pkg:kiwix.devdocs.all"]);
  let selectedModules = $state<OptionalModuleId[]>(["full_text_search", "personal_vault"]);
  let simStorageGib = $state<number>(16);
  let plan = $state<InstallationPlan | null>(null);

  let protocolProbe = $state<string>("pending");
  let errorMsg = $state<string | null>(null);

  let mountPkgId = $state<string>("local.demo");
  let mountPath = $state<string>("");
  let entryPath = $state<string>("");
  let activeDoc = $state<NormalizedDocument | null>(null);

  let notePath = $state<string>("ideas/first-note");
  let noteTitle = $state<string>("");
  let noteBody = $state<string>("");
  let clipUrl = $state<string>("");

  let searchQuery = $state<string>("");
  let searchMode = $state<SearchMode>("hybrid");
  let searchResults = $state<FusedSearchResult[]>([]);

  let graphCenterQuery = $state<string>("");
  let includeCandidates = $state<boolean>(true);
  let activeSubgraph = $state<GraphSubgraph | null>(null);
  let nearLat = $state<number>(40.4093);
  let nearLon = $state<number>(49.8671);
  let nearbyPins = $state<{ pin: { package_id: string; entry_path: string; title: string; lat: number; lon: number }; distance_km: number }[]>([]);

  let cardPrompt = $state<string>("");
  let cardAnswer = $state<string>("");
  let dueCards = $state<{ card_id: number; deck_name: string; front_prompt: string; back_answer: string }[]>([]);
  let calcExpr = $state<string>("142.65 / 146.52");
  let calcOut = $state<string>("");
  let cyberInput = $state<string>("ARK Offline Civilization Vault");
  let cyberOut = $state<string>("");

  let porterTarget = $state<TargetDeviceClass>("mobile_android");
  let porterLimitGib = $state<number>(8);
  let porterIncludeApp = $state<boolean>(true);
  let porterIncludeVault = $state<boolean>(true);
  let porterBundleDir = $state<string>("");
  let porterPairUrl = $state<string>("");
  let porterPreview = $state<PorterBudgetPreview | null>(null);
  let porterStatus = $state<string>("");

  let microOutPath = $state<string>("");
  let microBudgetMib = $state<number>(32);
  let microSummary = $state<string>("");

  function fmtBytes(bytes: number): string {
    if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(2)} GiB`;
    if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MiB`;
    return `${(bytes / 1024).toFixed(0)} KiB`;
  }

  async function refreshAll() {
    try {
      snapshot = await invoke<EngineSnapshot>("get_engine_snapshot");
      hardware = await invoke<HardwareTelemetry>("get_hardware_telemetry");
      catalog = await invoke<OverlayPackageManifest[]>("get_seed_catalog");
      dueCards = await invoke("get_due_flashcards", { limit: 10 });
      await recomputePlan();
      errorMsg = null;
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function recomputePlan() {
    try {
      plan = await invoke<InstallationPlan>("preview_resource_plan", {
        packageIds: selectedPkgIds,
        modules: selectedModules,
        buildIndexes: selectedModules.includes("full_text_search"),
      });
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function setResMode(mode: ResourceMode) {
    try {
      snapshot = await invoke<EngineSnapshot>("set_resource_mode", { mode });
      await recomputePlan();
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function applySimulatedDeviceSlider() {
    try {
      const storageBytes = Math.round(simStorageGib * 1024 * 1024 * 1024);
      const stagingBytes = Math.max(Math.round(storageBytes * 0.4), 128 * 1024 * 1024);
      const ramBytes = simStorageGib <= 4 ? 128 * 1024 * 1024 : 512 * 1024 * 1024;
      snapshot = await invoke<EngineSnapshot>("set_custom_budget_limits", {
        storageLimitBytes: storageBytes,
        stagingLimitBytes: stagingBytes,
        ramCeilingBytes: ramBytes,
      });
      await recomputePlan();
    } catch (err) {
      errorMsg = String(err);
    }
  }

  function togglePkg(id: string) {
    selectedPkgIds = selectedPkgIds.includes(id)
      ? selectedPkgIds.filter((x) => x !== id)
      : [...selectedPkgIds, id];
    void recomputePlan();
  }

  function toggleModule(id: OptionalModuleId) {
    selectedModules = selectedModules.includes(id)
      ? selectedModules.filter((x) => x !== id)
      : [...selectedModules, id];
    void recomputePlan();
  }

  async function mountAndIndex() {
    try {
      const pkg = mountPkgId.trim();
      await invoke("mount_local_package", { packageId: pkg, path: mountPath.trim() });
      await invoke("index_mounted_package", { packageId: pkg });
      await refreshAll();
      activeDoc = await invoke<NormalizedDocument>("open_package_document", {
        packageId: pkg,
        entryPath: entryPath.trim(),
      });
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function runSearch() {
    try {
      searchResults = await invoke<FusedSearchResult[]>("search_knowledge", {
        text: searchQuery,
        mode: searchMode,
        limit: 20,
      });
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function openDocumentFromHit(pkgId: string, targetEntry: string) {
    try {
      mountPkgId = pkgId;
      entryPath = targetEntry;
      activeDoc = await invoke<NormalizedDocument>("open_package_document", {
        packageId: pkgId,
        entryPath: targetEntry,
      });
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function savePersonalNote() {
    try {
      const saved = await invoke<{ entry_path: string }>("save_vault_note", {
        noteRelPath: notePath.trim(),
        title: noteTitle.trim(),
        markdownBody: noteBody,
      });
      await refreshAll();
      await openDocumentFromHit("ark:pkg:user.vault", saved.entry_path);
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function clipWebArticle() {
    try {
      const clipped = await invoke<{ entry_path: string }>("clip_web_url", {
        url: clipUrl.trim(),
      });
      await refreshAll();
      await openDocumentFromHit("ark:pkg:user.vault", clipped.entry_path);
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function loadGraphNeighborhood(center?: string) {
    try {
      const q = (center ?? graphCenterQuery).trim();
      if (!q) return;
      graphCenterQuery = q;
      activeSubgraph = await invoke<GraphSubgraph>("explore_knowledge_graph", {
        centerQuery: q,
        maxDepth: 2,
        maxNodes: 40,
        includeCandidates,
      });
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function handleNodeClick(node: GraphNode) {
    if (node.package_id && node.entry_path) {
      await openDocumentFromHit(node.package_id, node.entry_path);
    }
    await loadGraphNeighborhood(node.node_id);
  }

  async function handleEdgeReview(edgeId: number, accept: boolean) {
    try {
      await invoke("review_candidate_edge", { edgeId, accept });
      await loadGraphNeighborhood();
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function searchGeoNearby() {
    try {
      nearbyPins = await invoke("query_map_nearby", {
        lat: Number(nearLat),
        lon: Number(nearLon),
        radiusKm: 100.0,
        limit: 20,
      });
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function addFlashcard() {
    try {
      await invoke("create_flashcard", {
        deckName: "General",
        frontPrompt: cardPrompt,
        backAnswer: cardAnswer,
        sourcePackageId: activeDoc?.package_id ?? null,
        sourceEntryPath: activeDoc?.entry_path ?? null,
        sourceQuote: null,
      });
      cardPrompt = "";
      cardAnswer = "";
      await refreshAll();
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function rateCard(cardId: number, rating: "again" | "hard" | "good" | "easy") {
    try {
      await invoke("review_flashcard", { cardId, rating });
      await refreshAll();
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function runCalc() {
    try {
      const res = await invoke<{ formatted: string; hex_int: string | null }>("eval_scientific_calc", {
        expression: calcExpr,
      });
      calcOut = res.hex_int ? `${res.formatted} (${res.hex_int})` : res.formatted;
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function runSha256Tool() {
    try {
      const res = await invoke<{ result_text: string }>("execute_cyber_tool", {
        operation: { op: "sha256" },
        input: cyberInput,
      });
      cyberOut = res.result_text;
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function previewPorter() {
    try {
      const selectedCatalogPkgs = catalog
        .filter((c) => selectedPkgIds.includes(c.package_id))
        .map((c) => ({
          package_id: c.package_id,
          name: c.name,
          version: c.version,
          format: "zim",
          license_spdx: c.license_spdx,
          archive_bytes: c.download_bytes,
          index_bytes: c.estimated_index_bytes,
          archive_source_path: null,
          index_source_dir: null,
        }));
      porterPreview = await invoke<PorterBudgetPreview>("preview_porter_budget", {
        selection: {
          profile_id: "ark:profile:porter.custom",
          profile_name: "Custom Device Bundle",
          target_device: porterTarget,
          target_storage_limit_bytes: Math.round(porterLimitGib * 1024 * 1024 * 1024),
          target_ram_limit_bytes: porterTarget === "esp32_micro" ? 64 * 1024 : 384 * 1024 * 1024,
          app_installer: porterIncludeApp
            ? {
                target_class: porterTarget,
                file_name: porterTarget === "mobile_android" ? "ark-android-arm64.apk" : "ark-portable.bin",
                version: "0.1.0",
                size_bytes: 10 * 1024 * 1024,
                source_path: null,
              }
            : null,
          enabled_modules: selectedModules,
          packages: selectedCatalogPkgs,
          include_prebuilt_indexes: true,
          include_personal_vault: porterIncludeVault,
          estimated_vault_bytes: 4 * 1024 * 1024,
          include_learn_progress: true,
          estimated_learn_bytes: 1024 * 1024,
        },
      });
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function pullLanBundle() {
    if (!porterPairUrl.trim()) return;
    try {
      const rep = await invoke<{ copied_files: number; skipped_identical_files: number }>(
        "pull_porter_lan_bundle",
        { pairingUrl: porterPairUrl.trim() },
      );
      porterStatus = `Pulled ${rep.copied_files} files (${rep.skipped_identical_files} deduplicated)`;
      await refreshAll();
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function importFolderBundle() {
    if (!porterBundleDir.trim()) return;
    try {
      const rep = await invoke<{ copied_files: number; skipped_identical_files: number }>(
        "import_porter_bundle",
        { bundleDir: porterBundleDir.trim() },
      );
      porterStatus = `Imported ${rep.copied_files} files (${rep.skipped_identical_files} deduplicated)`;
      await refreshAll();
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function buildEsp32MicroVault() {
    if (!microOutPath.trim()) return;
    try {
      const rep = await invoke<{
        entry_count: number;
        final_file_bytes: number;
        crc32_hex: string;
      }>("compile_esp32_arkmicro", {
        packageIds: mountPath.trim() ? [mountPkgId.trim()] : [],
        includeVault: true,
        sdBudgetBytes: Math.round(microBudgetMib * 1024 * 1024),
        outputPath: microOutPath.trim(),
      });
      microSummary = `Compiled ${rep.entry_count} articles (${fmtBytes(rep.final_file_bytes)}, CRC32 ${rep.crc32_hex})`;
    } catch (err) {
      errorMsg = String(err);
    }
  }

  function handleReaderClick(event: MouseEvent) {
    const target = (event.target as HTMLElement | null)?.closest("a[data-ark-entry]");
    if (target) {
      event.preventDefault();
      const nextEntry = target.getAttribute("data-ark-entry");
      if (nextEntry) void openDocumentFromHit(mountPkgId.trim(), nextEntry);
    }
  }

  $effect(() => {
    void refreshAll().then(() => previewPorter());
    fetch("http://ark.localhost/system/probe.txt")
      .then((r) => (r.ok ? r.text() : `HTTP ${r.status}`))
      .then((t) => (protocolProbe = t))
      .catch(() => (protocolProbe = "browser-preview (Tauri custom protocol inactive)"));

    const syncVisibility = () => {
      const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches ?? false;
      const lifecycle = document.hidden ? "background" : "foreground";
      void invoke<EngineSnapshot>("update_mobile_runtime_state", {
        formFactor: null,
        lifecycle,
        thermal: "nominal",
        prefersReducedMotion: reduced,
      }).then((snap) => (snapshot = snap)).catch(() => {});
    };
    document.addEventListener("visibilitychange", syncVisibility);
    return () => document.removeEventListener("visibilitychange", syncVisibility);
  });
</script>

<!-- Neutral foundation harness: visual design system is deferred until author sign-off -->
<main style="padding: 1.75rem; max-width: 940px; margin: 0 auto; display: grid; gap: 1.15rem;">
  <header>
    <h1 style="font-size: 1.45rem; font-weight: 600;">ARK Core Foundation Harness (Milestone 8 Complete)</h1>
    <p style="opacity: 0.7; font-size: 0.88rem; margin-top: 0.2rem;">
      Zero-Copy VFS · Tantivy Hybrid Search · Atlas Graph &amp; PMTiles Maps · Vault · Learn FSRS · Toolbox · Porter · ESP32 .arkmicro
    </p>
  </header>

  {#if errorMsg}
    <p style="color: #ff7b72; font-size: 0.9rem;">Status: {errorMsg}</p>
  {/if}

  {#if snapshot && hardware}
    <section style="border: 1px solid #252a33; border-radius: 8px; padding: 0.95rem; display: grid; gap: 0.4rem; font-size: 0.88rem;">
      <div>
        <strong>Detected Host:</strong> {hardware.logical_cpu_cores} CPU cores ·
        Free Disk: {fmtBytes(hardware.free_disk_bytes)} / {fmtBytes(hardware.total_disk_bytes)} ·
        Available RAM: {fmtBytes(hardware.available_ram_bytes)} / {fmtBytes(hardware.total_ram_bytes)}
      </div>
      <div>
        <strong>Engine v{snapshot.engine_version}:</strong>
        Mounted: {snapshot.mounted_reader_count} · Maps: {snapshot.mounted_map_count} ·
        Indexed: {snapshot.indexed_package_count} ({snapshot.catalog_document_count} docs) ·
        Graph: {snapshot.graph_node_count} nodes / {snapshot.graph_edge_count} edges ·
        FSRS Cards: {snapshot.flashcard_due_count} due / {snapshot.flashcard_total_count} ·
        VFS: <code>{protocolProbe}</code>
      </div>
    </section>
  {/if}

  {#if plan && snapshot}
    <section style="border: 1px solid #252a33; border-radius: 8px; padding: 1rem; display: grid; gap: 0.75rem;">
      <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 0.5rem;">
        <strong>Resource Budget Configurator ("Game Graphics Bar" Engine)</strong>
        <div style="display: flex; gap: 0.35rem;">
          {#each ["eco", "balanced", "performance"] as const as rmode}
            <button
              type="button"
              onclick={() => setResMode(rmode)}
              style="padding: 0.25rem 0.65rem; font-size: 0.82rem; border-radius: 4px; border: 1px solid #303642; background: {snapshot.resource_mode === rmode ? '#1f2633' : 'transparent'}; color: inherit; cursor: pointer;"
            >
              {rmode}
            </button>
          {/each}
        </div>
      </div>

      <label style="font-size: 0.85rem; display: flex; align-items: center; gap: 0.75rem;">
        <span>Simulate Target Device Storage Limit ({simStorageGib} GiB):</span>
        <input type="range" min="1" max="64" step="1" bind:value={simStorageGib} oninput={applySimulatedDeviceSlider} style="flex: 1;" />
      </label>

      {#each [
        { label: "Persistent Disk Budget", meter: plan.budget_report.storage },
        { label: "Peak Staging Space", meter: plan.budget_report.staging },
        { label: "Active Module RAM Ceiling", meter: plan.budget_report.ram },
      ] as bar}
        <div style="display: grid; gap: 0.2rem; font-size: 0.83rem;">
          <div style="display: flex; justify-content: space-between;">
            <span>{bar.label}</span>
            <span>{fmtBytes(bar.meter.used_bytes)} / {fmtBytes(bar.meter.limit_bytes)} ({(bar.meter.utilization_permille / 10).toFixed(1)}%)</span>
          </div>
          <div style="height: 10px; background: #161922; border-radius: 5px; overflow: hidden; border: 1px solid #262c38;">
            <div
              style="height: 100%; width: {Math.min(bar.meter.utilization_permille / 10, 100)}%; background: {bar.meter.within_budget ? (bar.meter.utilization_permille > 800 ? '#d29922' : '#3fb950') : '#f85149'};"
            ></div>
          </div>
        </div>
      {/each}

      <div style="display: grid; grid-template-columns: 1fr 1fr; gap: 0.75rem; font-size: 0.85rem;">
        <div style="display: grid; gap: 0.3rem;">
          <strong>Knowledge Packages (Mirrors)</strong>
          {#each catalog as item}
            <label style="display: flex; gap: 0.45rem; align-items: center; cursor: pointer;">
              <input type="checkbox" checked={selectedPkgIds.includes(item.package_id)} onchange={() => togglePkg(item.package_id)} />
              <span>{item.name} ({fmtBytes(item.download_bytes)})</span>
            </label>
          {/each}
        </div>
        <div style="display: grid; gap: 0.3rem; align-content: start;">
          <strong>Engine Modules</strong>
          {#each ALL_MODULES as mod}
            <label style="display: flex; gap: 0.45rem; align-items: center; cursor: pointer;">
              <input type="checkbox" checked={selectedModules.includes(mod.id)} onchange={() => toggleModule(mod.id)} />
              <span>{mod.label}</span>
            </label>
          {/each}
        </div>
      </div>

      {#if plan.warnings.length > 0}
        <ul style="color: #f0883e; font-size: 0.83rem; padding-left: 1.1rem;">
          {#each plan.warnings as w}
            <li>{w}</li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}

  <section style="border: 1px solid #252a33; border-radius: 8px; padding: 1rem; display: grid; gap: 0.65rem;">
    <strong style="font-size: 0.92rem;">ARK Learn (FSRS Flashcards) &amp; Offline Toolbox</strong>
    <div style="display: grid; gap: 0.45rem; grid-template-columns: 1fr 1fr auto;">
      <input bind:value={cardPrompt} placeholder="Flashcard Question / Term" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <input bind:value={cardAnswer} placeholder="Answer / Formula" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={addFlashcard} style="padding: 0.4rem 0.9rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        Add Card
      </button>
    </div>

    {#if dueCards.length > 0}
      <div style="border: 1px solid #202530; border-radius: 6px; padding: 0.65rem; display: grid; gap: 0.4rem; font-size: 0.86rem;">
        <div><strong>Due Now:</strong> {dueCards[0].front_prompt} → <span style="opacity: 0.8;">{dueCards[0].back_answer}</span></div>
        <div style="display: flex; gap: 0.4rem;">
          {#each ["again", "hard", "good", "easy"] as const as r}
            <button type="button" onclick={() => rateCard(dueCards[0].card_id, r)} style="padding: 0.2rem 0.6rem; border-radius: 4px; border: 1px solid #303642; background: transparent; color: inherit; cursor: pointer;">
              {r}
            </button>
          {/each}
        </div>
      </div>
    {/if}

    <div style="display: grid; gap: 0.45rem; grid-template-columns: 1fr auto auto;">
      <input bind:value={calcExpr} onkeydown={(e) => e.key === "Enter" && runCalc()} placeholder="Scientific calc (e.g. 142.65/146.52 + sqrt(16))" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={runCalc} style="padding: 0.4rem 0.9rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        Eval
      </button>
      <code style="align-self: center; font-size: 0.88rem;">{calcOut}</code>
    </div>

    <div style="display: grid; gap: 0.45rem; grid-template-columns: 1fr auto;">
      <input bind:value={cyberInput} placeholder="CyberChef input..." style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={runSha256Tool} style="padding: 0.4rem 0.9rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        SHA-256
      </button>
    </div>
    {#if cyberOut}
      <code style="font-size: 0.78rem; word-break: break-all; opacity: 0.85;">{cyberOut}</code>
    {/if}
  </section>

  <section style="border: 1px solid #252a33; border-radius: 8px; padding: 1rem; display: grid; gap: 0.65rem;">
    <strong style="font-size: 0.92rem;">Atlas Mode: Hybrid Knowledge Graph &amp; Spatial Geo-Index (.pmtiles)</strong>
    <div style="display: grid; gap: 0.45rem; grid-template-columns: 1fr auto auto;">
      <input
        bind:value={graphCenterQuery}
        onkeydown={(e) => e.key === "Enter" && loadGraphNeighborhood()}
        placeholder="Explore concept or document title in Knowledge Graph..."
        style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;"
      />
      <label style="display: flex; align-items: center; gap: 0.35rem; font-size: 0.84rem;">
        <input type="checkbox" bind:checked={includeCandidates} onchange={() => loadGraphNeighborhood()} />
        <span>Show Inferred</span>
      </label>
      <button type="button" onclick={() => loadGraphNeighborhood()} style="padding: 0.4rem 0.9rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        Explore Graph
      </button>
    </div>

    {#if activeSubgraph && activeSubgraph.nodes.length > 0}
      <GraphCanvas
        subgraph={activeSubgraph}
        onSelectNode={handleNodeClick}
        onReviewEdge={handleEdgeReview}
      />
    {/if}

    <div style="display: grid; gap: 0.45rem; grid-template-columns: 1fr 1fr auto; margin-top: 0.25rem;">
      <input type="number" step="0.0001" bind:value={nearLat} placeholder="Latitude" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <input type="number" step="0.0001" bind:value={nearLon} placeholder="Longitude" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={searchGeoNearby} style="padding: 0.4rem 0.9rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        Find Nearby Articles (100 km)
      </button>
    </div>

    {#if nearbyPins.length > 0}
      <ul style="list-style: none; display: grid; gap: 0.35rem; font-size: 0.85rem;">
        {#each nearbyPins as item}
          <li style="display: flex; justify-content: space-between; border: 1px solid #202530; padding: 0.45rem 0.65rem; border-radius: 5px;">
            <button
              type="button"
              onclick={() => openDocumentFromHit(item.pin.package_id, item.pin.entry_path)}
              style="background: none; border: none; color: #79b8ff; cursor: pointer; padding: 0; font-weight: 600;"
            >
              {item.pin.title}
            </button>
            <span style="opacity: 0.7;">{item.distance_km.toFixed(1)} km ({item.pin.lat.toFixed(3)}, {item.pin.lon.toFixed(3)})</span>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <section style="border: 1px solid #252a33; border-radius: 8px; padding: 1rem; display: grid; gap: 0.6rem;">
    <div style="display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 0.5rem;">
      <strong style="font-size: 0.92rem;">ARK Porter (App + Modules + Data Transfer) &amp; Mobile Runtime</strong>
      {#if snapshot}
        <span style="font-size: 0.78rem; opacity: 0.75;">
          Form Factor: <code>{snapshot.form_factor}</code> · Motion Tier: <code>{snapshot.motion_tier}</code>
        </span>
      {/if}
    </div>
    <div style="display: flex; gap: 0.6rem; flex-wrap: wrap; align-items: center;">
      <select bind:value={porterTarget} onchange={previewPorter} style="padding: 0.38rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;">
        <option value="mobile_android">Android Phone (.apk + Data)</option>
        <option value="mobile_ios">iOS Phone / Tablet</option>
        <option value="usb_portable">USB / SD Portable Stick</option>
        <option value="desktop">Desktop PC</option>
        <option value="esp32_micro">ESP32 Micro (.arkmicro)</option>
      </select>
      <label style="font-size: 0.82rem;">
        Target Limit: <b>{porterLimitGib} GiB</b>
        <input type="range" min="1" max="128" bind:value={porterLimitGib} oninput={previewPorter} />
      </label>
      <label style="font-size: 0.82rem;"><input type="checkbox" bind:checked={porterIncludeApp} onchange={previewPorter} /> Bundle ARK App</label>
      <label style="font-size: 0.82rem;"><input type="checkbox" bind:checked={porterIncludeVault} onchange={previewPorter} /> Include Vault &amp; FSRS</label>
    </div>
    {#if porterPreview}
      <div style="font-size: 0.8rem; opacity: 0.85;">
        Projected Bundle: <b>{fmtBytes(porterPreview.total_bundle_bytes)}</b> ({(porterPreview.storage_meter.utilization_permille / 10).toFixed(1)}% of target bar) ·
        Target RAM: <b>{fmtBytes(porterPreview.estimated_target_ram_bytes)}</b> ·
        Fits Target: <b style="color: {porterPreview.fits_target ? '#56d364' : '#ff7b72'};">{porterPreview.fits_target ? "YES" : "OVER LIMIT"}</b>
      </div>
    {/if}
    <div style="display: grid; gap: 0.45rem; grid-template-columns: 1fr auto 1fr auto;">
      <input bind:value={porterBundleDir} placeholder="USB / Folder path to import" style="padding: 0.38rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={importFolderBundle} style="padding: 0.38rem 0.75rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">Import USB</button>
      <input bind:value={porterPairUrl} placeholder="http://192.168.x.x:port/pair/token" style="padding: 0.38rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={pullLanBundle} style="padding: 0.38rem 0.75rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">Pull Wi-Fi</button>
    </div>
    {#if porterStatus}
      <small style="color: #7ee787;">{porterStatus}</small>
    {/if}
    <div style="display: grid; gap: 0.45rem; grid-template-columns: auto 1fr auto; align-items: center; border-top: 1px solid #202530; padding-top: 0.55rem;">
      <label style="font-size: 0.8rem;">
        ESP32 SD Limit: <b>{microBudgetMib} MiB</b>
        <input type="range" min="1" max="512" bind:value={microBudgetMib} />
      </label>
      <input bind:value={microOutPath} placeholder="Output path for .arkmicro (e.g. D:/ark.arkmicro)" style="padding: 0.38rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={buildEsp32MicroVault} style="padding: 0.38rem 0.75rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">Compile .arkmicro</button>
    </div>
    {#if microSummary}
      <small style="color: #79c0ff;">{microSummary}</small>
    {/if}
  </section>

  <section style="border: 1px solid #252a33; border-radius: 8px; padding: 1rem; display: grid; gap: 0.6rem;">
    <strong style="font-size: 0.92rem;">Personal Vault (Markdown + [[Backlinks]]) &amp; Offline Web Clipper</strong>
    <div style="display: grid; gap: 0.45rem; grid-template-columns: 1fr 1fr auto;">
      <input bind:value={notePath} placeholder="notes/path" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <input bind:value={noteTitle} placeholder="Note Title" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={savePersonalNote} style="padding: 0.4rem 0.9rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        Save Note
      </button>
    </div>
    <textarea bind:value={noteBody} rows="2" placeholder="Write Markdown with [[Concept]] links..." style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px; font-family: inherit;"></textarea>
    <div style="display: grid; gap: 0.45rem; grid-template-columns: 1fr auto;">
      <input bind:value={clipUrl} placeholder="https://... clip article offline into Vault" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={clipWebArticle} style="padding: 0.4rem 0.9rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        Clip URL
      </button>
    </div>
  </section>

  <section style="border: 1px solid #252a33; border-radius: 8px; padding: 1rem; display: grid; gap: 0.6rem;">
    <strong style="font-size: 0.92rem;">Local Zero-Copy Mount (.zim / .epub / .pdf / Markdown), Index &amp; Search</strong>
    <div style="display: grid; gap: 0.5rem; grid-template-columns: 1fr 2fr 1fr auto;">
      <input bind:value={mountPkgId} placeholder="package id" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <input bind:value={mountPath} placeholder="Path to .zim or Markdown directory" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <input bind:value={entryPath} placeholder="Entry (blank = main)" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={mountAndIndex} style="padding: 0.4rem 0.9rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        Mount &amp; Index
      </button>
    </div>

    <div style="display: grid; gap: 0.5rem; grid-template-columns: 1fr auto auto;">
      <input
        bind:value={searchQuery}
        onkeydown={(e) => e.key === "Enter" && runSearch()}
        placeholder="Search titles and document contents (RU / EN)..."
        style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;"
      />
      <select bind:value={searchMode} style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;">
        <option value="hybrid">Hybrid</option>
        <option value="lexical">Lexical</option>
        <option value="exact">Exact</option>
      </select>
      <button type="button" onclick={runSearch} style="padding: 0.4rem 0.95rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        Search
      </button>
    </div>

    {#if searchResults.length > 0}
      <ul style="list-style: none; display: grid; gap: 0.45rem;">
        {#each searchResults as hit}
          <li style="border: 1px solid #202530; border-radius: 6px; padding: 0.65rem;">
            <button
              type="button"
              onclick={() => openDocumentFromHit(hit.package_id, hit.entry_path)}
              style="background: none; border: none; color: #79b8ff; font-weight: 600; cursor: pointer; text-align: left; padding: 0;"
            >
              {hit.title}
            </button>
            <div style="font-size: 0.76rem; opacity: 0.65;">
              {hit.package_id} · <code>{hit.entry_path}</code> · RRF: {hit.rrf_score.toFixed(4)}
            </div>
            <p style="font-size: 0.86rem; margin-top: 0.3rem;">{@html hit.snippet}</p>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  {#if activeDoc}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <article
      onclick={handleReaderClick}
      style="border: 1px solid #252a33; border-radius: 8px; padding: 1.2rem; display: grid; gap: 0.75rem; line-height: 1.6;"
    >
      <header style="border-bottom: 1px solid #252a33; padding-bottom: 0.5rem;">
        <h2 style="font-size: 1.25rem;">{activeDoc.title}</h2>
        <small style="opacity: 0.7;">
          Source: {activeDoc.provenance.source_title} ({activeDoc.provenance.format}) · License: {activeDoc.provenance.license ?? "unspecified"}
        </small>
      </header>
      <div>{@html activeDoc.safe_html}</div>
    </article>
  {/if}
</main>
