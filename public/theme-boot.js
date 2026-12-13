/*
 * Applies the saved colour theme before the app's first paint, so the wrong
 * theme never flashes on start-up. It reads the "paint cache" that
 * src/services/themes.ts writes whenever the theme changes. With nothing
 * saved, the defaults in src/styles/tokens.css apply.
 *
 * Kept as a plain external script (not inline) so it passes the
 * Content-Security-Policy `script-src 'self'`.
 */
(function () {
  try {
    var cache = JSON.parse(window.localStorage.getItem("nova.theme.paint") || "null");
    if (!cache) return;
    var entry = cache.fixed;
    if (cache.kind === "system") {
      var dark = cache.systemDark;
      // In a browser, the live OS setting is known right away. In the desktop
      // app the window theme arrives a moment later, so the last known value
      // from the previous run is used until then.
      if (!("__TAURI_INTERNALS__" in window) && window.matchMedia) {
        dark = window.matchMedia("(prefers-color-scheme: dark)").matches;
      }
      entry = dark ? cache.dark : cache.light;
    }
    if (!entry || !entry.vars) return;
    var root = document.documentElement;
    for (var name in entry.vars) {
      if (Object.prototype.hasOwnProperty.call(entry.vars, name) && name.indexOf("--") === 0) {
        root.style.setProperty(name, String(entry.vars[name]));
      }
    }
    root.style.colorScheme = entry.scheme === "light" ? "light" : "dark";
    root.dataset.theme = String(entry.id);
    root.dataset.themeMode = entry.scheme === "light" ? "light" : "dark";
  } catch (error) {
    // A broken cache only means the default theme shows until React applies the saved one.
  }
})();
