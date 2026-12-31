<script lang="ts">
  interface Props {
    width: number;
    minWidth?: number;
    maxWidth?: number;
    defaultWidth: number;
    storageKey: string;
    label?: string;
    onResize: (nextWidth: number) => void;
  }

  let {
    width,
    minWidth = 200,
    maxWidth = 520,
    defaultWidth,
    storageKey,
    label = "Resize sidebar",
    onResize,
  }: Props = $props();

  let dragging = $state(false);

  function clamp(val: number): number {
    return Math.round(Math.min(maxWidth, Math.max(minWidth, val)));
  }

  function persist(nextWidth: number) {
    try {
      localStorage.setItem(storageKey, String(nextWidth));
    } catch {}
  }

  function handlePointerDown(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    const startX = e.clientX;
    const startW = width;
    dragging = true;
    const target = e.currentTarget as HTMLElement | null;
    try {
      target?.setPointerCapture(e.pointerId);
    } catch {}

    const onMove = (ev: PointerEvent) => {
      const next = clamp(startW + (ev.clientX - startX));
      onResize(next);
    };
    const onUp = (ev: PointerEvent) => {
      const finalW = clamp(startW + (ev.clientX - startX));
      onResize(finalW);
      persist(finalW);
      dragging = false;
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  }

  function resetDefault() {
    const next = clamp(defaultWidth);
    onResize(next);
    persist(next);
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  role="separator"
  aria-orientation="vertical"
  aria-label={label}
  aria-valuemin={minWidth}
  aria-valuemax={maxWidth}
  aria-valuenow={Math.round(width)}
  tabindex="0"
  title="{label} (double-click to reset)"
  class={["sidebar-resizer", dragging && "dragging"]}
  onpointerdown={handlePointerDown}
  ondblclick={resetDefault}
  onkeydown={(e) => {
    if (e.key === "ArrowLeft") {
      e.preventDefault();
      const next = clamp(width - 16);
      onResize(next);
      persist(next);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      const next = clamp(width + 16);
      onResize(next);
      persist(next);
    }
  }}
></div>

<style>
  .sidebar-resizer {
    position: relative;
    width: 6px;
    flex-shrink: 0;
    cursor: col-resize;
    background: transparent;
    touch-action: none;
    z-index: 12;
  }
  .sidebar-resizer::before {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    left: 2px;
    width: 1px;
    background: var(--ark-line);
    transition: width 0.12s ease, background-color 0.12s ease, left 0.12s ease;
  }
  .sidebar-resizer:hover::before,
  .sidebar-resizer.dragging::before,
  .sidebar-resizer:focus-visible::before {
    left: 1px;
    width: 3px;
    background: var(--ark-accent);
  }
  .sidebar-resizer:focus-visible {
    outline: none;
  }
  @media (max-width: 780px) {
    .sidebar-resizer {
      display: none;
    }
  }
</style>
