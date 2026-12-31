import { useEffect, type RefObject } from "react";
import { trappedFocusTarget } from "../lib/focusTrap.ts";

const FOCUSABLE = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "[tabindex]:not([tabindex='-1'])",
].join(",");

export function useFocusTrap<T extends HTMLElement>(
  open: boolean,
  containerRef: RefObject<T | null>,
): void {
  useEffect(() => {
    if (!open) return;
    const container = containerRef.current;
    if (!container) return;
    const previous = document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null;
    const focusable = () =>
      Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
        (element) =>
          element.getAttribute("aria-hidden") !== "true" &&
          element.getClientRects().length > 0,
      );

    (focusable()[0] ?? container).focus({ preventScroll: true });
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Tab") return;
      const target = event.target instanceof Element
        ? event.target.closest('[role="dialog"][aria-modal="true"]')
        : null;
      if (target !== container) return;
      const next = trappedFocusTarget(
        focusable(),
        document.activeElement instanceof HTMLElement ? document.activeElement : null,
        event.shiftKey,
      );
      event.preventDefault();
      event.stopPropagation();
      (next ?? container).focus({ preventScroll: true });
    };
    container.addEventListener("keydown", onKeyDown);
    return () => {
      container.removeEventListener("keydown", onKeyDown);
      previous?.focus({ preventScroll: true });
    };
  }, [open, containerRef]);
}
