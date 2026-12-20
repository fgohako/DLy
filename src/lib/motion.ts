import type { Transition, Variants } from "motion/react";

/** Snappy spring for pills, buttons, toggles, and compact UI feedback. */
export const springSnappy: Transition = {
  type: "spring",
  stiffness: 440,
  damping: 34,
  mass: 0.8,
};

/** Balanced spring for FLIP layout transitions and shared-element morphs. */
export const springLayout: Transition = {
  type: "spring",
  stiffness: 350,
  damping: 32,
  mass: 0.9,
};

/** Gentle spring for modals, lightboxes, and overlay sheets. */
export const springGentle: Transition = {
  type: "spring",
  stiffness: 260,
  damping: 28,
};

/** Exponential deceleration curve for opacity/transform crossfades. */
export const easeOutExpo = [0.16, 1, 0.3, 1] as const;

export const tactileTap = { scale: 0.96 } as const;
export const tactileHover = { y: -1 } as const;

/** Caps stagger delays so large 200-item galleries stay snappy. */
export function cappedStagger(index: number, step = 0.025, max = 0.22): number {
  if (!Number.isFinite(index) || index <= 0) return 0;
  return Math.min(index * step, max);
}

/** Respects user reduced-motion preferences by collapsing animated transitions. */
export function resolveTransition(
  transition: Transition,
  reduced: boolean | null | undefined,
): Transition {
  if (reduced) {
    return { duration: 0.01 };
  }
  return transition;
}

/** Directional GPU-composited variants (transform + opacity only) for view switches. */
export function getViewVariants(
  direction: number,
  reduced: boolean | null | undefined,
): Variants {
  if (reduced) {
    return {
      initial: { opacity: 0 },
      animate: { opacity: 1, transition: { duration: 0.01 } },
      exit: { opacity: 0, transition: { duration: 0.01 } },
    };
  }
  const offset = direction >= 0 ? 18 : -18;
  return {
    initial: { opacity: 0, x: offset, scale: 0.992 },
    animate: {
      opacity: 1,
      x: 0,
      scale: 1,
      transition: {
        x: springLayout,
        scale: springLayout,
        opacity: { duration: 0.2, ease: easeOutExpo },
      },
    },
    exit: {
      opacity: 0,
      x: -offset * 0.6,
      scale: 0.992,
      transition: {
        duration: 0.14,
        ease: easeOutExpo,
      },
    },
  };
}
