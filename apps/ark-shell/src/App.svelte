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
    micro_format_version: number;
    budget_report: {
      storage: BudgetMeter;
      staging: BudgetMeter;
      ram: BudgetMeter;
      background_jobs_allowed: boolean;
    };
  }

  let snapshot = $state<EngineSnapshot | null>(null);
  let protocolProbe = $state<string>("pending");
  let errorMsg = $state<string | null>(null);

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
<main style="padding: 2rem; max-width: 720px; margin: 0 auto; display: grid; gap: 1.25rem;">
  <header>
    <h1 style="font-size: 1.5rem; font-weight: 600;">ARK Core Foundation Harness</h1>
    <p style="opacity: 0.7; font-size: 0.9rem; margin-top: 0.25rem;">
      Neutral IPC &amp; zero-copy protocol bootstrap (awaiting custom UI design specification).
    </p>
  </header>

  {#if errorMsg}
    <p style="color: #ff7b72; font-size: 0.9rem;">IPC Status: {errorMsg}</p>
  {/if}

  {#if snapshot}
    <section style="border: 1px solid #252a33; border-radius: 8px; padding: 1rem; display: grid; gap: 0.5rem;">
      <div><strong>Core Version:</strong> {snapshot.engine_version} (<code>.arkmicro</code> v{snapshot.micro_format_version})</div>
      <div><strong>Active Mode:</strong> <code>{snapshot.active_mode}</code></div>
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
</main>
