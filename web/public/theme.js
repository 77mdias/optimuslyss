// Theme before first paint, so a dark setup never flashes light (design §11.6).
// A file, not an inline script: the desktop CSP (`default-src 'self'`) blocks inline code.
try {
  var p = JSON.parse(localStorage.getItem("oly.prefs") || "{}");
  var dark = p.theme === "dark" || (p.theme !== "light" && matchMedia("(prefers-color-scheme: dark)").matches);
  if (dark) document.documentElement.classList.add("dark");
  if (p.lang) document.documentElement.lang = p.lang;
} catch (e) {}
