// Search and filters for the model list. Without this script the whole list
// still shows.
(function () {
  var form = document.getElementById("models-tools");
  var count = document.getElementById("models-count");
  var GIB_SHARE = 0.97; // The same limit as "Tight fit" in the app.
  var models = Array.prototype.map.call(document.querySelectorAll(".model"), function (card) {
    return {
      card: card,
      text: (card.id + " " + card.textContent).toLowerCase(),
      sizes: Array.prototype.map.call(card.querySelectorAll(".model-sizes li"), function (item) {
        return { item: item, need: Number(item.dataset.need), uses: item.dataset.uses.split(" "), pick: item.hasAttribute("data-pick") };
      }),
    };
  });

  function apply() {
    var words = form.elements.search.value.toLowerCase().split(/\s+/).filter(Boolean);
    var use = form.elements.use.value;
    var memory = Number(form.elements.memory.value);
    var picks = form.elements.picks.checked;
    var families = 0;
    var total = 0;
    models.forEach(function (model) {
      var fitting = 0;
      model.sizes.forEach(function (size) {
        var ok = (!picks || size.pick) && (!use || size.uses.indexOf(use) >= 0) && (!memory || size.need <= memory * GIB_SHARE);
        size.item.toggleAttribute("data-out", !ok);
        if (ok) fitting += 1;
      });
      var show =
        fitting > 0 &&
        words.every(function (word) {
          return model.text.indexOf(word) >= 0;
        });
      model.card.hidden = !show;
      if (show) {
        families += 1;
        total += fitting;
      }
    });
    count.textContent =
      families === 0
        ? "No models match. Try another word or filter."
        : total + (total === 1 ? " model" : " models") + " in " + families + (families === 1 ? " family" : " families");
  }

  form.hidden = false;
  form.addEventListener("input", apply);
  form.addEventListener("submit", function (event) {
    event.preventDefault();
  });
  apply();
})();
