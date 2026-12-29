<script lang="ts">
  import lottie, { type AnimationItem } from "lottie-web/build/player/lottie_light";
  import { loadTintedLottieData } from "../lib/icons";
  import { themeStore } from "../lib/theme.svelte";
  import type { MotionTier } from "../lib/types";

  interface Props {
    name: string;
    size?: number;
    loop?: boolean;
    motionTier?: MotionTier;
    onComplete?: () => void;
    class?: string;
  }

  let {
    name,
    size = 48,
    loop = false,
    motionTier = "essential",
    onComplete,
    class: className = "",
  }: Props = $props();

  let hostEl = $state<HTMLDivElement | null>(null);
  let activeAnim: AnimationItem | null = null;

  function dispose() {
    if (activeAnim) {
      activeAnim.destroy();
      activeAnim = null;
    }
  }

  $effect(() => {
    const targetName = name;
    const shouldLoop = loop;
    const tier = motionTier;
    const inkRgb = themeStore.inkRgbNormalized;
    const el = hostEl;

    if (!el || tier === "off") {
      dispose();
      return;
    }

    let cancelled = false;
    void loadTintedLottieData(targetName, inkRgb).then((data) => {
      if (cancelled || !data || !el) return;
      dispose();
      el.replaceChildren();
      const anim = lottie.loadAnimation({
        container: el,
        renderer: "svg",
        loop: shouldLoop,
        autoplay: true,
        animationData: data,
      });
      activeAnim = anim;
      if (!shouldLoop && onComplete) {
        anim.addEventListener("complete", () => {
          onComplete();
        });
      }
    });

    return () => {
      cancelled = true;
      dispose();
    };
  });
</script>

{#if motionTier !== "off"}
  <div
    bind:this={hostEl}
    class="ark-special-lottie {className}"
    style="width: {size}px; height: {size}px;"
    aria-hidden="true"
  ></div>
{/if}

<style>
  .ark-special-lottie {
    display: inline-grid;
    place-items: center;
    flex-shrink: 0;
    line-height: 0;
  }
  .ark-special-lottie :global(svg) {
    width: 100% !important;
    height: 100% !important;
    display: block;
  }
</style>
