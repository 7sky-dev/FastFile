// Applies the saved theme before the first paint, so dark mode never flashes white.
// A classic (blocking) script on purpose; kept as a file because the CSP forbids inline scripts.
(function () {
  // `?theme=dark` overrides the saved choice (screenshots, design review).
  var saved = new URLSearchParams(location.search).get("theme") || localStorage.getItem("fastfile.theme") || "system";
  var dark = saved === "dark" || (saved === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.classList.toggle("dark", dark);
})();
