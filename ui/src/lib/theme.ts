// Light and dark theme of the page.

const dark = window.matchMedia("(prefers-color-scheme: dark)");

/** Follows the theme of the system. Returns a function that stops it. */
export function followSystemTheme(): () => void {
  const apply = () => {
    document.documentElement.classList.toggle("dark", dark.matches);
  };
  apply();
  dark.addEventListener("change", apply);
  return () => dark.removeEventListener("change", apply);
}
