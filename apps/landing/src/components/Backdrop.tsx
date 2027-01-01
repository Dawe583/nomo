import { lazy, Suspense } from "react";
import { useReducedMotion } from "motion/react";

// Lazy through a local re-export: importing the package root dynamically would
// ship every shader in it, because no export can be tree-shaken away.
const Dithering = lazy(() => import("./dithering"));

/** The animated smoke behind the whole page. Fixed, so it costs one canvas however long the page is. */
export function Backdrop({ dark }: { dark: boolean }) {
  const reduce = useReducedMotion();
  const narrow = matchMedia("(max-width: 639px)").matches;
  return (
    <div className="pointer-events-none fixed inset-0 z-0" aria-hidden="true" style={{ opacity: narrow ? (dark ? 0.1 : 0.16) : dark ? 0.17 : 0.34 }}>
      <Suspense fallback={null}>
        <Dithering style={{ width: "100%", height: "100%" }} colorBack="#00000000" colorFront={dark ? "#ff705e" : "#a81f10"} shape="warp" type="4x4" size={3} speed={reduce ? 0 : 0.4} minPixelRatio={1} maxPixelCount={1280 * 720} />
      </Suspense>
    </div>
  );
}
