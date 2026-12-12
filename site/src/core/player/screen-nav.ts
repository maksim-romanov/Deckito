import { all, prefersReducedMotion } from "../dom";

/** Keeps the dots on the right edge in step with the screen in view, and scrolls to a screen on request. */
export function bindScreenNavigation(): void {
  const dots = all<HTMLElement>(document, "nav [data-goto]");
  for (const control of all<HTMLElement>(document, "[data-goto]")) {
    control.addEventListener("click", () => {
      document
        .getElementById(control.dataset["goto"] ?? "")
        ?.scrollIntoView({ behavior: prefersReducedMotion() ? "auto" : "smooth" });
    });
  }
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        for (const dot of dots) dot.setAttribute("aria-current", String(dot.dataset["goto"] === entry.target.id));
      }
    },
    { rootMargin: "-45% 0px -45% 0px" },
  );
  for (const screen of all<HTMLElement>(document, ".screen")) observer.observe(screen);
}
