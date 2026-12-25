<script lang="ts">
  import lottie, { type AnimationItem } from "lottie-web/build/player/lottie_light";
  import {
    getStaticSvg,
    hasLottieForIcon,
    isEssentialMotionIcon,
    loadTintedLottieData,
  } from "../lib/icons";
  import { themeStore } from "../lib/theme.svelte";
  import type { MotionTier } from "../lib/types";

  interface Props {
    name: string;
    size?: number;
    motionTier?: MotionTier;
    playTrigger?: number;
    class?: string;
  }

  let {
    name,
    size = 18,
    motionTier = "essential",
    playTrigger = 0,
    class: className = "",
  }: Props = $props();

  let hostEl = $state<HTMLSpanElement | null>(null);
  let playing = $state(false);
  let activeAnim: AnimationItem | null = null;
  let lastTrigger = 0;

  const svgMarkup = $derived(getStaticSvg(name));

  function canAnimate(): boolean {
    if (!hasLottieForIcon(name)) return false;
    if (motionTier === "off") return false;
    if (motionTier === "essential") return isEssentialMotionIcon(name);
    return true;
  }

  function stopAndDispose() {
    if (activeAnim) {
      activeAnim.destroy();
      activeAnim = null;
    }
    playing = false;
  }

  async function triggerAnimation() {
    if (!canAnimate() || playing || !hostEl) return;
    const data = await loadTintedLottieData(name, themeStore.inkRgbNormalized);
    if (!data || !hostEl) return;

    stopAndDispose();
    const mountTarget = hostEl.querySelector(".ark-lottie-slot");
    if (!mountTarget) return;
    mountTarget.replaceChildren();

    playing = true;
    const anim = lottie.loadAnimation({
      container: mountTarget,
      renderer: "svg",
      loop: false,
      autoplay: true,
      animationData: data,
    });
    activeAnim = anim;
    anim.addEventListener("complete", () => {
      stopAndDispose();
    });
  }

  $effect(() => {
    if (playTrigger > 0 && playTrigger !== lastTrigger) {
      lastTrigger = playTrigger;
      void triggerAnimation();
    }
  });

  $effect(() => {
    return () => stopAndDispose();
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<span
  bind:this={hostEl}
  class="ark-icon {className}"
  style="width: {size}px; height: {size}px;"
  onpointerenter={() => void triggerAnimation()}
  aria-hidden="true"
>
  <span class={["ark-svg-slot", playing && "is-hidden"]}>
    {@html svgMarkup}
  </span>
  <span class={["ark-lottie-slot", !playing && "is-hidden"]}></span>
</span>

<style>
  .ark-icon {
    display: inline-grid;
    place-items: center;
    position: relative;
    flex-shrink: 0;
    line-height: 0;
    color: inherit;
    user-select: none;
  }
  .ark-svg-slot,
  .ark-lottie-slot {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
  }
  .ark-svg-slot :global(svg),
  .ark-lottie-slot :global(svg) {
    width: 100% !important;
    height: 100% !important;
    display: block;
  }
  .is-hidden {
    display: none !important;
  }
</style>
