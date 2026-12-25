<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";

  type WorkspaceMode = "library" | "atlas" | "vault_learn" | "toolbox";
  type ResourceMode = "eco" | "balanced" | "performance" | "custom";

  interface BudgetMeter {
    used_bytes: number;
    limit_bytes: number;
    utilization_permille: number;
    within_budget: boolean;
  }

  interface EngineSnapshot {
    engine_version: string;
    active_mode: WorkspaceMode;
    resource_mode: ResourceMode;
    installed_package_count: number;
    mounted_reader_count: number;
    micro_format_version: number;
    budget_report: {
      storage: BudgetMeter;
      staging: BudgetMeter;
      ram: BudgetMeter;
      background_jobs_allowed: boolean;
    };
  }

  interface OutlineHeading {
    level: number;
    text: string;
    anchor: string;
  }

  interface NormalizedDocument {
    document_id: string;
    package_id: string;
    title: string;
    entry_path: string;
    mime_type: string;
    safe_html: string;
    outline: OutlineHeading[];
    provenance: {
      format: "zim" | "markdown";
      source_title: string;
      license: string | null;
      language: string | null;
    };
  }

  let snapshot = $state<EngineSnapshot | null>(null);
  let protocolProbe = $state<string>("pending");
  let errorMsg = $state<string | null>(null);

  let mountPkgId = $state<string>("local.demo");
  let mountPath = $state<string>("");
  let entryPath = $state<string>("");
  let activeDoc = $state<NormalizedDocument | null>(null);

  async function refreshSnapshot() {
    try {
      snapshot = await invoke<EngineSnapshot>("get_engine_snapshot");
      errorMsg = null;
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function switchMode(mode: WorkspaceMode) {
    try {
      snapshot = await invoke<EngineSnapshot>("set_workspace_mode", { mode });
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function mountAndOpen() {
    try {
      await invoke("mount_local_package", {
        packageId: mountPkgId.trim(),
        path: mountPath.trim(),
      });
      await refreshSnapshot();
      activeDoc = await invoke<NormalizedDocument>("open_package_document", {
        packageId: mountPkgId.trim(),
        entryPath: entryPath.trim(),
      });
      errorMsg = null;
    } catch (err) {
      errorMsg = String(err);
    }
  }

  async function openInternalEntry(targetPath: string) {
    try {
      entryPath = targetPath;
      activeDoc = await invoke<NormalizedDocument>("open_package_document", {
        packageId: mountPkgId.trim(),
        entryPath: targetPath,
      });
      errorMsg = null;
    } catch (err) {
      errorMsg = String(err);
    }
  }

  function handleReaderClick(event: MouseEvent) {
    const target = (event.target as HTMLElement | null)?.closest("a[data-ark-entry]");
    if (target) {
      event.preventDefault();
      const nextEntry = target.getAttribute("data-ark-entry");
      if (nextEntry) {
        void openInternalEntry(nextEntry);
      }
    }
  }

  async function probeArkProtocol() {
    try {
      const response = await fetch("http://ark.localhost/system/probe.txt");
      protocolProbe = response.ok ? await response.text() : `HTTP ${response.status}`;
    } catch {
      protocolProbe = "browser-preview (Tauri custom protocol inactive)";
    }
  }

  $effect(() => {
    void refreshSnapshot();
    void probeArkProtocol();
  });
</script>

<!-- Neutral foundation harness: visual design system is deferred until author sign-off -->
<main style="padding: 2rem; max-width: 860px; margin: 0 auto; display: grid; gap: 1.25rem;">
  <header>
    <h1 style="font-size: 1.5rem; font-weight: 600;">ARK Core &amp; Zero-Copy Reader Harness</h1>
    <p style="opacity: 0.7; font-size: 0.9rem; margin-top: 0.25rem;">
      Milestone 1 diagnostic shell (.zim &amp; Markdown zero-copy reader + sanitized HTML &amp; ark:// streaming).
    </p>
  </header>

  {#if errorMsg}
    <p style="color: #ff7b72; font-size: 0.9rem;">Status: {errorMsg}</p>
  {/if}

  {#if snapshot}
    <section style="border: 1px solid #252a33; border-radius: 8px; padding: 1rem; display: grid; gap: 0.45rem; font-size: 0.92rem;">
      <div><strong>Core Version:</strong> {snapshot.engine_version} (<code>.arkmicro</code> v{snapshot.micro_format_version})</div>
      <div><strong>Active Mode:</strong> <code>{snapshot.active_mode}</code> | <strong>Mounted Readers:</strong> {snapshot.mounted_reader_count}</div>
      <div><strong>Resource Governor:</strong> <code>{snapshot.resource_mode}</code> (Background allowed: {snapshot.budget_report.background_jobs_allowed ? "yes" : "no"})</div>
      <div><strong>RAM Ceiling Utilization:</strong> {(snapshot.budget_report.ram.utilization_permille / 10).toFixed(1)}%</div>
      <div><strong>Zero-Copy VFS Protocol:</strong> <code>{protocolProbe}</code></div>
    </section>

    <nav style="display: flex; gap: 0.5rem; flex-wrap: wrap;">
      {#each ["library", "atlas", "vault_learn", "toolbox"] as const as mode}
        <button
          type="button"
          onclick={() => switchMode(mode)}
          style="padding: 0.45rem 0.85rem; border-radius: 6px; border: 1px solid #303642; background: {snapshot.active_mode === mode ? '#1f2633' : 'transparent'}; color: inherit; cursor: pointer;"
        >
          {mode}
        </button>
      {/each}
    </nav>
  {/if}

  <section style="border: 1px solid #252a33; border-radius: 8px; padding: 1rem; display: grid; gap: 0.65rem;">
    <strong style="font-size: 0.95rem;">Test Zero-Copy Package (.zim file or Markdown folder)</strong>
    <div style="display: grid; gap: 0.5rem; grid-template-columns: 1fr 2fr 1fr auto;">
      <input bind:value={mountPkgId} placeholder="package id" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <input bind:value={mountPath} placeholder="Path to .zim or Markdown directory" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <input bind:value={entryPath} placeholder="Entry (blank = main)" style="padding: 0.4rem; background: #141820; border: 1px solid #303642; color: inherit; border-radius: 4px;" />
      <button type="button" onclick={mountAndOpen} style="padding: 0.4rem 0.9rem; border-radius: 4px; border: 1px solid #3b4455; background: #1f2633; color: inherit; cursor: pointer;">
        Open
      </button>
    </div>
  </section>

  {#if activeDoc}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <article
      onclick={handleReaderClick}
      style="border: 1px solid #252a33; border-radius: 8px; padding: 1.25rem; display: grid; gap: 0.75rem; line-height: 1.6;"
    >
      <header style="border-bottom: 1px solid #252a33; padding-bottom: 0.6rem;">
        <h2 style="font-size: 1.3rem;">{activeDoc.title}</h2>
        <small style="opacity: 0.7;">
          Source: {activeDoc.provenance.source_title} ({activeDoc.provenance.format}) · Path: <code>{activeDoc.entry_path}</code> · License: {activeDoc.provenance.license ?? "unspecified"}
        </small>
      </header>
      <div>{@html activeDoc.safe_html}</div>
    </article>
  {/if}
</main>
