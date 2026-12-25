import rawLogoMark from "../../../../assets/logo/logo-mark.svg?raw";

const rawSvgModules = import.meta.glob<string>("../../../../assets/icons/*.svg", {
  query: "?raw",
  import: "default",
  eager: true,
});

const lazyLottieModules = import.meta.glob<Record<string, unknown>>(
  "../../../../assets/lotties/*.json",
  {
    import: "default",
  },
);

function sanitizeSvg(raw: string): string {
  return raw
    .replace(/<\?xml[^>]*\?>/gi, "")
    .replace(/<!DOCTYPE[^>]*>/gi, "")
    .replace(/<script[\s\S]*?<\/script>/gi, "")
    .replace(/\son[a-z]+\s*=\s*["'][^"']*["']/gi, "")
    .trim();
}

const SVG_REGISTRY = new Map<string, string>();
for (const [pathKey, rawSvg] of Object.entries(rawSvgModules)) {
  const fileName = pathKey.split("/").pop() ?? "";
  const iconName = fileName.replace(/\.svg$/i, "");
  if (iconName) {
    SVG_REGISTRY.set(iconName, sanitizeSvg(rawSvg));
  }
}
SVG_REGISTRY.set("logo-mark", sanitizeSvg(rawLogoMark));

const LOTTIE_LOADERS = new Map<string, () => Promise<Record<string, unknown>>>();
for (const [pathKey, loader] of Object.entries(lazyLottieModules)) {
  const fileName = pathKey.split("/").pop() ?? "";
  const lottieName = fileName.replace(/\.json$/i, "");
  if (lottieName) {
    LOTTIE_LOADERS.set(lottieName, loader);
  }
}

const LOTTIE_CACHE = new Map<string, Record<string, unknown>>();

export function getStaticSvg(name: string): string {
  return SVG_REGISTRY.get(name) ?? SVG_REGISTRY.get("node-concept") ?? "";
}

export function hasLottieForIcon(name: string): boolean {
  return LOTTIE_LOADERS.has(name);
}

export function isEssentialMotionIcon(name: string): boolean {
  return (
    name.startsWith("nav-") ||
    name === "act-search" ||
    name === "act-download" ||
    name === "act-card-create" ||
    name === "act-qr" ||
    name === "ui-theme-light" ||
    name === "ui-theme-dark"
  );
}

export async function loadTintedLottieData(
  name: string,
  inkRgb: [number, number, number],
): Promise<Record<string, unknown> | null> {
  let base = LOTTIE_CACHE.get(name);
  if (!base) {
    const loader = LOTTIE_LOADERS.get(name);
    if (!loader) return null;
    base = await loader();
    LOTTIE_CACHE.set(name, base);
  }

  const copy = JSON.parse(JSON.stringify(base)) as Record<string, unknown>;
  const [tr, tg, tb] = inkRgb;

  function recolor(node: unknown) {
    if (!node || typeof node !== "object") return;
    const rec = node as Record<string, unknown>;
    if (
      (rec.ty === "st" || rec.ty === "fl") &&
      rec.c &&
      typeof rec.c === "object" &&
      (rec.c as Record<string, unknown>).a === 0 &&
      Array.isArray((rec.c as Record<string, unknown>).k)
    ) {
      const k = (rec.c as { k: number[] }).k;
      const [r = 0, g = 0, b = 0, a = 1] = k;
      if (r < 0.3 && g < 0.3 && b < 0.3) {
        (rec.c as { k: number[] }).k = [tr, tg, tb, a];
      }
    }
    for (const val of Object.values(rec)) {
      if (Array.isArray(val)) val.forEach(recolor);
      else if (val && typeof val === "object") recolor(val);
    }
  }

  recolor(copy);
  return copy;
}
