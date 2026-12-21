// Light/dark toggle shared by every page. The saved choice is applied before
// first paint by a small inline script in each page's <head>.
(function () {
  var root = document.documentElement;
  var button = document.getElementById("theme-toggle");
  function label() {
    var next = root.getAttribute("data-theme-effective") === "dark" ? "light" : "dark";
    button.setAttribute("aria-label", "Switch to " + next + " mode");
    button.title = "Switch to " + next + " mode";
  }
  button.addEventListener("click", function () {
    var next = root.getAttribute("data-theme-effective") === "dark" ? "light" : "dark";
    root.setAttribute("data-theme", next);
    root.setAttribute("data-theme-effective", next);
    try {
      localStorage.setItem("nova-site-theme", next);
    } catch (e) {}
    label();
  });
  // Keep following the system theme until the visitor picks one.
  if (window.matchMedia) {
    window.matchMedia("(prefers-color-scheme: light)").addEventListener("change", function (event) {
      if (root.hasAttribute("data-theme")) return;
      root.setAttribute("data-theme-effective", event.matches ? "light" : "dark");
      label();
    });
  }
  label();
})();
